//! Views.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{RwLock as AsyncRwLock, RwLockReadGuard, RwLockWriteGuard, watch};
use tokio::time::Instant;

use super::item::{IntoItem, Item};
use super::layout::from_model;
use crate::components::Component;
use crate::enums::ComponentType;
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, Mutex, RwLock};
use crate::state::State;
use crate::{Interaction, Message};

/// How long a callback waits for its turn. Discord drops interactions that get no response within
/// three seconds, so waiting any longer would be pointless.
const PATIENCE: Duration = Duration::from_millis(2500);

/// A view of any type, as messages and the dispatcher see it.
pub(crate) trait ErasedView: Any + Send + Sync {
    fn core(&self) -> &Core;
    /// The `components` of the message payload.
    fn to_components(&self) -> Vec<Value>;
    /// The payload for showing a modal. An error for other views.
    fn to_modal(&self) -> Result<Value>;
    /// Handles a submitted modal.
    fn submit(self: Arc<Self>, interaction: Interaction) -> BoxFuture<'static, ()>;
    /// Handles one use of an item: checks, callback and error handling.
    fn dispatch(self: Arc<Self>, item: Item, interaction: Interaction) -> BoxFuture<'static, ()>;
    fn on_timeout(self: Arc<Self>) -> BoxFuture<'static, ()>;

    fn has_components_v2(&self) -> bool {
        self.core().children().iter().any(Item::is_v2)
    }
    fn is_dispatchable(&self) -> bool {
        self.core().walk_children().iter().any(Item::is_dispatchable)
    }
    fn is_finished(&self) -> bool {
        self.core().stopped.borrow().is_some()
    }
    fn timeout(&self) -> Option<Duration> {
        self.core().timer.lock().timeout
    }
    fn set_timeout(&self, timeout: Option<Duration>) {
        let mut timer = self.core().timer.lock();
        timer.timeout = timeout;
        timer.expiry = timeout.map(|timeout| Instant::now() + timeout);
        self.core().timer_changed.notify_one();
    }
}

impl dyn ErasedView {
    /// Called once the view is part of a message, so that it can receive interactions.
    pub(crate) fn attached(self: &Arc<Self>, state: &State, message_id: Option<u64>) {
        state.view_store.add_view(&AnyView(self.clone()), message_id);
        *self.core().state.lock() = Some(Arc::downgrade(state));
        self.set_timeout(self.timeout());
        let mut timer = self.core().timer.lock();
        if !timer.running {
            timer.running = true;
            tokio::spawn(watch_timeout(Arc::downgrade(self)));
        }
    }

    /// Ends the view. Returns false if it had already ended.
    fn finish(self: &Arc<Self>, timed_out: bool) -> bool {
        let first = self.core().stopped.send_if_modified(|stopped| {
            let first = stopped.is_none();
            stopped.get_or_insert(timed_out);
            first
        });
        if let Some(state) = self.core().state.lock().take().and_then(|state| state.upgrade()) {
            state.view_store.remove_view(&AnyView(self.clone()));
        }
        self.core().timer_changed.notify_one();
        first
    }
}

/// Ends the view when nobody has used it for its timeout.
async fn watch_timeout(view: Weak<dyn ErasedView>) {
    loop {
        let Some(strong) = view.upgrade() else { return };
        if strong.is_finished() {
            return;
        }
        let expiry = strong.core().timer.lock().expiry;
        if expiry.is_some_and(|expiry| expiry <= Instant::now()) {
            if strong.finish(true) {
                strong.on_timeout().await;
            }
            return;
        }
        // The timer must not keep a view alive that everyone else has dropped.
        let core = strong.shared_timer();
        drop(strong);
        tokio::select! {
            () = core.notified() => {}
            () = async { match expiry {
                Some(expiry) => tokio::time::sleep_until(expiry).await,
                None => std::future::pending().await,
            } } => {}
        }
    }
}

impl dyn ErasedView {
    fn shared_timer(&self) -> Arc<tokio::sync::Notify> {
        self.core().timer_changed.clone()
    }
}

#[derive(Default)]
struct Timer {
    timeout: Option<Duration>,
    expiry: Option<Instant>,
    running: bool,
}

/// What a view is, which decides the items it takes and how they are sent.
pub(crate) enum Kind {
    View,
    Layout,
    Modal(Mutex<ModalParts>),
}

pub(crate) struct ModalParts {
    title: Option<String>,
    pub(crate) custom_id: String,
}

const DEFAULT_TIMEOUT: Option<Duration> = Some(Duration::from_secs(180));

/// The part of a view that does not depend on its type.
pub(crate) struct Core {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    children: RwLock<Vec<Item>>,
    timer: Mutex<Timer>,
    timer_changed: Arc<tokio::sync::Notify>,
    /// `None` while the view runs, then whether it timed out.
    stopped: watch::Sender<Option<bool>>,
    /// Set while the view receives interactions.
    state: Mutex<Option<Weak<crate::state::ConnectionState>>>,
    /// The message the view was last stored under.
    pub(crate) cache_key: Mutex<Option<u64>>,
}

impl Core {
    fn new(timeout: Option<Duration>, kind: Kind) -> Self {
        Self {
            kind,
            id: super::item::random_id(),
            children: RwLock::default(),
            timer: Mutex::new(Timer { timeout, ..Timer::default() }),
            timer_changed: Arc::default(),
            stopped: watch::Sender::new(None),
            state: Mutex::new(None),
            cache_key: Mutex::new(None),
        }
    }

    pub(crate) fn children(&self) -> Vec<Item> {
        self.children.read().clone()
    }

    pub(crate) fn walk_children(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for child in self.children() {
            out.push(child.clone());
            out.extend(child.walk_children());
        }
        out
    }

    pub(crate) fn is_persistent(&self) -> bool {
        self.timer.lock().timeout.is_none() && self.children().iter().all(Item::is_persistent)
    }

    /// Whether the view can take this item and everything inside it.
    pub(crate) fn check_space(&self, item: &Item) -> Result<()> {
        let total = self.walk_children().len() + 1 + item.walk_children().len();
        if matches!(self.kind, Kind::Layout) && total > 40 {
            return Err(Error::value("maximum number of children exceeded (40)"));
        }
        Ok(())
    }

    /// Puts the answers of a submitted modal into its items.
    fn fill(&self, interaction: &Interaction) {
        let Some(data) = &interaction.data else { return };
        let items = self.walk_children();
        let mut left: Vec<_> = data.components.iter().collect();
        while let Some(submitted) = left.pop() {
            left.extend(&submitted.components);
            left.extend(submitted.component.as_deref());
            let Some(custom_id) = &submitted.custom_id else { continue };
            match items.iter().find(|item| item.custom_id().as_ref() == Some(custom_id)) {
                Some(item) => item.read(|c| c.handle_submit(interaction, data, submitted)),
                None => {
                    log::debug!(
                        "Modal interaction referencing unknown item custom_id {custom_id}. Discarding"
                    );
                }
            }
        }
    }

    /// Adds an item at the top level.
    fn add(&self, item: &Item) -> Result<()> {
        match self.kind {
            Kind::View => return self.add_to_row(item),
            Kind::Modal(_) if self.children().len() >= 5 => {
                return Err(Error::value("maximum number of children exceeded (5)"));
            }
            _ => {}
        }
        self.check_space(item)?;
        self.children.write().push(item.clone());
        Ok(())
    }

    /// Puts an item into the first row with space, or the row it asks for.
    fn add_to_row(&self, item: &Item) -> Result<()> {
        let mut children = self.children.write();
        if children.len() >= 25 {
            return Err(Error::value("maximum number of children exceeded"));
        }
        if item.is_v2() {
            return Err(Error::value("v2 items cannot be added to this view"));
        }
        let mut weights = [0u8; 5];
        for child in children.iter() {
            let row = *child.0.common().rendered_row.lock();
            weights[usize::from(row.unwrap_or(0)).min(4)] += child.width();
        }
        let width = item.width();
        let row = match item.row() {
            Some(row) => {
                let total = weights[usize::from(row).min(4)] + width;
                if total > 5 {
                    return Err(Error::value(format!("item would not fit at row {row} ({total} > 5 width)")));
                }
                row
            }
            None => weights
                .iter()
                .position(|weight| weight + width <= 5)
                .ok_or_else(|| Error::value("could not find open space for item"))? as u8,
        };
        *item.0.common().rendered_row.lock() = Some(row);
        children.push(item.clone());
        Ok(())
    }
}

/// A view of any type. Cloning it is cheap, and clones are the same view.
#[derive(Clone)]
pub struct AnyView(pub(crate) Arc<dyn ErasedView>);

impl fmt::Debug for AnyView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<View timeout={:?} children={}>", self.0.timeout(), self.children().len())
    }
}
impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.0.core().id == other.0.core().id
    }
}
impl Eq for AnyView {}

impl AnyView {
    /// A unique ID, generated when the view is created.
    pub fn id(&self) -> &str {
        &self.0.core().id
    }

    /// The items in the view.
    pub fn children(&self) -> Vec<Item> {
        self.0.core().children()
    }

    /// The items in the view, the items inside those and so on.
    pub fn walk_children(&self) -> Vec<Item> {
        self.0.core().walk_children()
    }

    /// Finds an item by its number.
    pub fn find_item(&self, id: i32) -> Option<Item> {
        self.walk_children().into_iter().find(|item| item.id() == Some(id))
    }

    /// Finds an item by the name of the function or field it comes from.
    pub fn get_item(&self, name: &str) -> Option<Item> {
        self.walk_children().into_iter().find(|item| item.name() == Some(name))
    }

    /// Adds an item. Fails if there is no space for it.
    pub fn add_item(&self, item: impl IntoItem) -> Result<()> {
        let item = item.into_item();
        self.0.core().add(&item)?;
        item.set_view(Some(Arc::downgrade(&self.0)));
        Ok(())
    }

    /// Removes an item, if it is in the view.
    pub fn remove_item(&self, item: impl IntoItem) {
        let item = item.into_item();
        let mut children = self.0.core().children.write();
        let before = children.len();
        children.retain(|child| *child != item);
        if children.len() != before {
            item.set_view(None);
        }
    }

    /// Removes all items.
    pub fn clear_items(&self) {
        for item in self.0.core().children.write().drain(..) {
            item.set_view(None);
        }
    }

    /// Puts an item in the place of another one, which may be the same.
    pub(crate) fn swap_item(&self, old: &Item, new: &Item) {
        if old == new {
            return;
        }
        *new.0.common().rendered_row.lock() = *old.0.common().rendered_row.lock();
        match old.parent() {
            Some(parent) => parent.swap(old, new),
            None => {
                for child in self.0.core().children.write().iter_mut().filter(|child| *child == old) {
                    *child = new.clone();
                }
            }
        }
        new.set_view(Some(Arc::downgrade(&self.0)));
    }

    /// Updates the items to how Discord says they look now.
    pub(crate) fn refresh(&self, components: &[Component]) {
        let items: Vec<_> = self.walk_children().into_iter().filter(Item::is_dispatchable).collect();
        let mut left: Vec<_> = components.iter().collect();
        while let Some(component) = left.pop() {
            match component {
                Component::ActionRow(row) => left.extend(&row.children),
                Component::Container(container) => left.extend(&container.children),
                Component::Section(section) => left.extend(section.accessory.as_deref()),
                _ => {}
            }
            let Some(custom_id) = component.custom_id() else { continue };
            match items.iter().find(|item| item.custom_id().as_deref() == Some(custom_id)) {
                Some(item) => item.read(|c| c.refresh_component(component)),
                None => {
                    log::debug!(
                        "View interaction referenced an unknown item custom_id {custom_id}. Discarding"
                    );
                }
            }
        }
    }

    /// How long the view waits without being used. `None` means forever.
    pub fn timeout(&self) -> Option<Duration> {
        self.0.timeout()
    }

    /// Changes the timeout and starts it over.
    pub fn set_timeout(&self, timeout: Option<Duration>) {
        self.0.set_timeout(timeout);
    }

    /// Stops listening. Anyone in [`wait`](Self::wait) continues.
    pub fn stop(&self) {
        self.0.finish(false);
    }

    /// Whether the view has stopped or timed out.
    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    /// Whether the view is part of a message and receives interactions.
    pub fn is_dispatching(&self) -> bool {
        self.0.core().state.lock().is_some()
    }

    /// Whether the view has items that cause interactions.
    pub fn is_dispatchable(&self) -> bool {
        self.0.is_dispatchable()
    }

    /// Whether the view needs a message with version 2 components.
    pub fn has_components_v2(&self) -> bool {
        self.0.has_components_v2()
    }

    /// How many items there are in total, including those inside of others.
    pub fn total_children_count(&self) -> usize {
        self.0.core().walk_children().len()
    }

    /// Converts to Discord's JSON.
    pub fn to_components(&self) -> Vec<Value> {
        self.0.to_components()
    }

    /// Whether the view can outlive a restart: no timeout, and chosen custom IDs everywhere.
    pub fn is_persistent(&self) -> bool {
        self.0.core().is_persistent()
    }

    /// Waits until the view stops. Returns true if it timed out.
    pub async fn wait(&self) -> bool {
        let mut stopped = self.0.core().stopped.subscribe();
        let result = stopped.wait_for(Option::is_some).await;
        result.is_ok_and(|stopped| *stopped == Some(true))
    }
}

/// An item with the function that handles it. Used by generated code.
#[doc(hidden)]
pub struct ItemDef<T: ViewState> {
    item: Item,
    callback: Callback<T>,
    parent: Option<Item>,
}
type Callback<T> = fn(Arc<ViewCore<T>>, Interaction, Item) -> BoxFuture<'static, Result<()>>;

impl<T: ViewState> ItemDef<T> {
    #[doc(hidden)]
    pub fn new(item: impl IntoItem, callback: Callback<T>) -> Self {
        Self { item: item.into_item(), callback, parent: None }
    }

    #[doc(hidden)]
    #[must_use]
    pub fn __parent(mut self, parent: impl IntoItem) -> Self {
        self.parent = Some(parent.into_item());
        self
    }
}

/// The type behind a [`View`]. The `#[ui::view]` attribute implements this.
///
/// The methods with a leading `__` are for generated code. Hooks such as `on_timeout` are written as
/// functions in the `#[ui::view]` block. The others can be called on `self` in callbacks.
///
/// Callbacks that take `&mut self` run one at a time; those that take `&self` can run together. A
/// callback waits up to 2.5 seconds for its turn, because Discord gives up on an interaction after
/// three. If that is not enough, `on_error` is called. So a slow callback can hold others up, but
/// never forever, and waiting for something inside a callback cannot deadlock the view.
pub trait ViewState: Sized + Send + Sync + 'static {
    #[doc(hidden)]
    fn __timeout() -> Option<Option<Duration>> {
        None
    }
    #[doc(hidden)]
    fn __title() -> Option<&'static str> {
        None
    }
    #[doc(hidden)]
    fn __custom_id() -> Option<&'static str> {
        None
    }
    #[doc(hidden)]
    fn __fields(&self) -> Vec<Item> {
        Vec::new()
    }
    #[doc(hidden)]
    fn __items(&self) -> Vec<ItemDef<Self>> {
        Vec::new()
    }

    /// Decides whether an interaction is processed. Allows everything by default.
    fn interaction_check(&self, interaction: Interaction) -> impl Future<Output = Result<bool>> + Send {
        let _ = interaction;
        async { Ok(true) }
    }

    /// Called when the view times out. Does nothing by default.
    fn on_timeout(&mut self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    /// Called when a check or callback fails. Logs the error by default.
    ///
    /// In a `#[ui::modal]` block, `on_error` takes only the interaction and the error, because no single
    /// item failed.
    fn on_error(
        &self,
        interaction: Interaction,
        error: Error,
        item: Item,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = interaction;
        async move {
            log::error!(
                "Ignoring exception in view {} for item {item:?}: {error:?}",
                std::any::type_name::<Self>()
            );
            Ok(())
        }
    }

    /// Called when a [`Modal`] is submitted. Does nothing by default.
    fn on_submit(&mut self, interaction: Interaction) -> impl Future<Output = Result<()>> + Send {
        let _ = interaction;
        async { Ok(()) }
    }

    /// `on_error` of a modal, which has no item to blame.
    #[doc(hidden)]
    fn __on_modal_error(
        &self,
        interaction: Interaction,
        error: Error,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = interaction;
        async move {
            log::error!("Ignoring exception in modal {}: {error:?}", std::any::type_name::<Self>());
            Ok(())
        }
    }

    /// The view that this belongs to.
    ///
    /// # Panics
    ///
    /// Panics on a value that is not inside a [`View`].
    #[track_caller]
    fn view(&self) -> AnyView {
        match view_of(self) {
            Some(view) => view,
            None => panic!("this {} is not inside a View", std::any::type_name::<Self>()),
        }
    }

    /// Stops the view. See [`AnyView::stop`].
    fn stop(&self) {
        self.view().stop();
    }

    /// The items in the view.
    fn children(&self) -> Vec<Item> {
        self.view().children()
    }
}

/// The items in the fields of a struct, which `#[derive(ui::Items)]` finds.
pub trait Items {
    /// The items in the order of the fields, each named after its field.
    fn items(&self) -> Vec<Item>;
}

/// Finds the fields of a state that derives [`Items`], and none for a state that does not.
#[doc(hidden)]
pub struct Fields<'a, T>(pub &'a T);

impl<T: Items> Fields<'_, T> {
    pub fn fields(&self) -> Vec<Item> {
        self.0.items()
    }
}

/// The fallback of [`Fields`]: an inherent method wins over a method of a trait.
#[doc(hidden)]
pub trait NoFields {
    fn fields(&self) -> Vec<Item> {
        Vec::new()
    }
}
impl<T> NoFields for Fields<'_, T> {}

/// A view without state, for building one by hand with [`AnyView::add_item`].
impl ViewState for () {}

type Address = (usize, TypeId);
/// Where the state of each view lives, so that `self` can find its view.
static VIEWS: LazyLock<Mutex<HashMap<Address, Weak<dyn ErasedView>>>> = LazyLock::new(Mutex::default);

fn address<T: 'static>(state: &T) -> Address {
    (std::ptr::from_ref(state).addr(), TypeId::of::<T>())
}

fn view_of<T: 'static>(state: &T) -> Option<AnyView> {
    VIEWS.lock().get(&address(state))?.upgrade().map(AnyView)
}

#[doc(hidden)]
pub struct ViewCore<T: ViewState> {
    core: Core,
    /// Fixed for as long as the view lives, because the state never moves inside its `Arc`.
    address: Address,
    state: AsyncRwLock<T>,
}

impl<T: ViewState> Drop for ViewCore<T> {
    fn drop(&mut self) {
        VIEWS.lock().remove(&self.address);
    }
}

fn busy() -> Error {
    Error::client(
        "Another callback of this view is still running. Let callbacks that take long use `&self` instead of `&mut self`.",
    )
}

impl<T: ViewState> ViewCore<T> {
    /// Waits for a turn with shared access.
    #[doc(hidden)]
    pub async fn read(&self) -> Result<RwLockReadGuard<'_, T>> {
        tokio::time::timeout(PATIENCE, self.state.read()).await.map_err(|_| busy())
    }

    /// Waits for a turn with exclusive access.
    #[doc(hidden)]
    pub async fn write(&self) -> Result<RwLockWriteGuard<'_, T>> {
        tokio::time::timeout(PATIENCE, self.state.write()).await.map_err(|_| busy())
    }
}

impl<T: ViewState> ErasedView for ViewCore<T> {
    fn core(&self) -> &Core {
        &self.core
    }

    fn to_components(&self) -> Vec<Value> {
        let children = self.core.children();
        if matches!(self.core.kind, Kind::Layout) {
            return children.iter().map(Item::to_component_dict).collect();
        }
        let rows = (0..5).map(|row| {
            let row = children.iter().filter(|item| *item.0.common().rendered_row.lock() == Some(row));
            row.map(Item::to_component_dict).collect::<Vec<_>>()
        });
        rows.filter(|row| !row.is_empty()).map(|row| json!({ "type": 1, "components": row })).collect()
    }

    fn to_modal(&self) -> Result<Value> {
        let Kind::Modal(parts) = &self.core.kind else {
            return Err(Error::type_("expected a modal, not another view"));
        };
        let mut children = self.core.children();
        children.sort_by_key(|item| item.row().unwrap_or(0));
        let components = children.iter().map(|item| {
            let component = item.to_component_dict();
            let needs_row = matches!(
                item.type_(),
                ComponentType::TextInput
                    | ComponentType::Select
                    | ComponentType::UserSelect
                    | ComponentType::RoleSelect
                    | ComponentType::MentionableSelect
                    | ComponentType::ChannelSelect
            );
            if needs_row { json!({ "type": 1, "components": [component] }) } else { component }
        });
        let components: Vec<_> = components.collect();
        let parts = parts.lock();
        let title = parts.title.as_ref().ok_or_else(|| Error::value("Modal must have a title"))?;
        Ok(json!({ "custom_id": parts.custom_id, "title": title, "components": components }))
    }

    fn submit(self: Arc<Self>, interaction: Interaction) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            if self.is_finished() {
                return;
            }
            let run = async {
                self.set_timeout(self.timeout());
                self.core.fill(&interaction);
                if !self.read().await?.interaction_check(interaction.clone()).await? {
                    return Ok(());
                }
                self.write().await?.on_submit(interaction.clone()).await?;
                let view: Arc<dyn ErasedView> = self.clone();
                view.finish(false);
                Ok(())
            };
            if let Err(error) = guarded(run).await {
                let state = self.state.read().await;
                if let Err(error) = guarded(state.__on_modal_error(interaction, error)).await {
                    log::error!("Ignoring exception in on_error of a modal: {error:?}");
                }
            }
        })
    }

    fn dispatch(self: Arc<Self>, item: Item, interaction: Interaction) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            if self.is_finished() {
                return;
            }
            let run = async {
                item.refresh_state(&interaction);
                if !item.run_checks(&interaction).await?
                    || !self.read().await?.interaction_check(interaction.clone()).await?
                {
                    return Ok(());
                }
                self.set_timeout(self.timeout());
                item.callback(interaction.clone()).await
            };
            if let Err(error) = guarded(run).await {
                let state = self.state.read().await;
                if let Err(error) = guarded(state.on_error(interaction, error, item)).await {
                    log::error!("Ignoring exception in on_error of a view: {error:?}");
                }
            }
        })
    }

    fn on_timeout(self: Arc<Self>) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            if let Err(error) = guarded(self.state.write().await.on_timeout()).await {
                log::error!("Ignoring exception in on_timeout of a view: {error:?}");
            }
        })
    }
}

/// Declares the typed handles, which differ in what they are made of and share everything else.
macro_rules! view_types {
    ($($(#[$meta:meta])* $name:ident)*) => {$(
        $(#[$meta])*
        pub struct $name<T: ViewState = ()> {
            inner: Arc<ViewCore<T>>,
            any: AnyView,
        }

        impl<T: ViewState> $name<T> {
            /// Gets back the typed view from one of any type, such as [`Button::view`](super::Button::view)
            /// returns. `None` if it has another state type.
            pub fn downcast(view: &AnyView) -> Option<Self> {
                let core: Arc<dyn Any + Send + Sync> = view.0.clone();
                Some(Self { inner: core.downcast().ok()?, any: view.clone() })
            }
        }

        impl<T: ViewState> Clone for $name<T> {
            fn clone(&self) -> Self {
                Self { inner: self.inner.clone(), any: self.any.clone() }
            }
        }

        impl<T: ViewState> std::ops::Deref for $name<T> {
            type Target = AnyView;
            fn deref(&self) -> &AnyView {
                &self.any
            }
        }

        impl<T: ViewState> fmt::Debug for $name<T> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.any.fmt(f)
            }
        }

        impl<T: ViewState> $name<T> {
            /// The state, for reading. Callbacks with `&mut self` wait until the result is dropped, so do
            /// not keep it across [`wait`](AnyView::wait).
            pub async fn state(&self) -> RwLockReadGuard<'_, T> {
                self.inner.state.read().await
            }

            /// The state, for changing it from outside of a callback.
            pub async fn state_mut(&self) -> RwLockWriteGuard<'_, T> {
                self.inner.state.write().await
            }
        }

        impl<T: ViewState> IntoView for $name<T> {
            fn into_view(self) -> Option<AnyView> {
                Some(self.any)
            }
        }
        impl<T: ViewState> IntoView for &$name<T> {
            fn into_view(self) -> Option<AnyView> {
                Some(self.any.clone())
            }
        }
    )*};
}

view_types! {
    /// Components under a message, with the state that their callbacks work on.
    ///
    /// ```no_run
    /// use discord::prelude::*;
    ///
    /// #[derive(Default)]
    /// struct Confirm {
    ///     value: Option<bool>,
    /// }
    ///
    /// #[ui::view(timeout = 60)]
    /// impl Confirm {
    ///     #[ui::button(label = "Confirm", style = ButtonStyle::Green)]
    ///     async fn confirm(&mut self, interaction: Interaction, button: Button) {
    ///         interaction.response.send_message("Confirmed").await?;
    ///         self.value = Some(true);
    ///         self.stop();
    ///     }
    /// }
    ///
    /// # async fn f(ctx: Context) -> discord::Result<()> {
    /// let view = View::new(Confirm::default());
    /// ctx.send("Are you sure?").view(&view).await?;
    /// view.wait().await;
    /// if view.state().await.value == Some(true) { /* ... */ }
    /// # Ok(()) }
    /// ```
    ///
    /// Cloning a view is cheap, and clones are the same view. All methods of [`AnyView`] work here too.
    View

    /// A message that is built from components, with the state that their callbacks work on.
    ///
    /// The message has no content or embeds; use [`TextDisplay`](super::TextDisplay) and the other
    /// items. A layout view holds up to 40 items, counting those inside other items.
    ///
    /// ```no_run
    /// use discord::prelude::*;
    /// use discord::ui::{ActionRow, Container, LayoutView, Separator, TextDisplay};
    ///
    /// #[derive(ui::Items)]
    /// struct Layout {
    ///     #[item(Container::new((TextDisplay::new("# Hello"), Separator::new())))]
    ///     container: Container,
    ///     #[item(ActionRow::new(()))]
    ///     action_row: ActionRow,
    /// }
    ///
    /// #[ui::view]
    /// impl Layout {
    ///     #[ui::button(parent = action_row, label = "Click me")]
    ///     async fn click(&mut self, interaction: Interaction, button: Button) {
    ///         interaction.response.send_message("Clicked!").await?;
    ///     }
    /// }
    ///
    /// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
    /// channel.send("").view(LayoutView::new(Layout::default())).await?;
    /// # Ok(()) }
    /// ```
    LayoutView

    /// A form that pops up in response to an interaction.
    ///
    /// ```no_run
    /// use discord::prelude::*;
    /// use discord::ui::{Modal, TextInput};
    ///
    /// #[derive(ui::Items)]
    /// struct Feedback {
    ///     #[item(TextInput::new().label("Name"))]
    ///     name: TextInput,
    /// }
    ///
    /// #[ui::modal(title = "Feedback")]
    /// impl Feedback {
    ///     async fn on_submit(&self, interaction: Interaction) {
    ///         interaction.response.send_message(format!("Thanks, {}!", self.name.value())).await?;
    ///     }
    /// }
    ///
    /// # async fn f(interaction: Interaction) -> discord::Result<()> {
    /// interaction.response.send_modal(Modal::new(Feedback::default())).await?;
    /// # Ok(()) }
    /// ```
    Modal
}

/// Puts a state and its items into a view.
#[track_caller]
fn build<T: ViewState>(state: T, kind: Kind, timeout: Option<Duration>) -> (Arc<ViewCore<T>>, AnyView) {
    let (fields, items) = (state.__fields(), state.__items());
    let mut inner = Arc::new(ViewCore {
        core: Core::new(T::__timeout().unwrap_or(timeout), kind),
        address: (0, TypeId::of::<T>()),
        state: AsyncRwLock::new(state),
    });
    if let Some(core) = Arc::get_mut(&mut inner) {
        core.address = address(core.state.get_mut());
    }
    let any = AnyView(inner.clone());
    VIEWS.lock().insert(inner.address, Arc::downgrade(&any.0));

    let check = |result: Result<()>| {
        if let Err(error) = result {
            panic!("{}: {error}", std::any::type_name::<T>());
        }
    };
    for field in fields {
        check(any.add_item(field));
    }
    for ItemDef { item, callback, parent } in items {
        let (core, this) = (Arc::downgrade(&inner), Arc::downgrade(&item.0));
        *item.0.common().callback.write() =
            Some(Arc::new(move |interaction| match (core.upgrade(), this.upgrade()) {
                (Some(core), Some(item)) => callback(core, interaction, Item(item)),
                _ => Box::pin(async { Ok(()) }),
            }));
        check(match parent {
            Some(parent) => parent.push(item),
            None => any.add_item(item),
        });
    }
    (inner, any)
}

impl<T: ViewState> View<T> {
    /// Creates a view around its state.
    ///
    /// # Panics
    ///
    /// Panics if the items of the `#[ui::view]` block do not fit, for example six buttons in one
    /// row, where discord.py raises `ValueError`.
    #[track_caller]
    pub fn new(state: T) -> Self {
        let (inner, any) = build(state, Kind::View, DEFAULT_TIMEOUT);
        Self { inner, any }
    }
}

impl<T: ViewState> LayoutView<T> {
    /// Creates a layout view around its state. The fields of the state come first, then the items of
    /// the `#[ui::view]` block that have no `parent`.
    ///
    /// # Panics
    ///
    /// Panics if there are more than 40 items, where discord.py raises `ValueError`.
    #[track_caller]
    pub fn new(state: T) -> Self {
        let (inner, any) = build(state, Kind::Layout, DEFAULT_TIMEOUT);
        Self { inner, any }
    }
}

impl View<()> {
    /// Makes a view from the components of a message, for changing them. The items do nothing when they
    /// are used.
    ///
    /// Fails if the message has components that only fit in a [`LayoutView`].
    pub fn from_message(message: &Message) -> Result<Self> {
        let view = Self::new(());
        let mut row = 0;
        for component in &message.components {
            let Some(item) = from_model(component) else { continue };
            let children =
                if item.type_() == ComponentType::ActionRow { item.children() } else { vec![item.clone()] };
            for child in children {
                if child.is_v2() {
                    let kind = child.type_();
                    return Err(Error::value(format!("{kind:?} cannot be added to View")));
                }
                if child.parent().is_some() {
                    item.remove(&child);
                }
                *child.0.common().row.lock() = Some(row);
                view.add_item(child)?;
            }
            row += 1;
        }
        Ok(view)
    }
}

impl LayoutView<()> {
    /// Makes a view from the components of a message, for changing them. The items do nothing when they
    /// are used.
    pub fn from_message(message: &Message) -> Result<Self> {
        let view = Self::new(());
        for item in message.components.iter().filter_map(from_model) {
            view.add_item(item)?;
        }
        Ok(view)
    }
}

impl<T: ViewState> LayoutView<T> {
    /// How many items there are in total, which Discord limits to 40.
    pub fn total_children_count(&self) -> usize {
        self.walk_children().len()
    }

    /// The number of characters in all texts, which Discord limits to 4000.
    pub fn content_length(&self) -> usize {
        self.walk_children().iter().map(Item::content_length).sum()
    }
}

impl<T: ViewState> Modal<T> {
    /// Creates a modal around its state, without a timeout unless `#[ui::modal]` sets one.
    ///
    /// # Panics
    ///
    /// Panics if there are more than 5 items, where discord.py raises `ValueError`.
    #[track_caller]
    pub fn new(state: T) -> Self {
        let parts = ModalParts {
            title: T::__title().map(str::to_owned),
            custom_id: T::__custom_id().map_or_else(super::item::random_id, str::to_owned),
        };
        let (inner, any) = build(state, Kind::Modal(Mutex::new(parts)), None);
        Self { inner, any }
    }

    fn change(self, change: impl FnOnce(&mut ModalParts)) -> Self {
        if let Kind::Modal(parts) = &self.inner.core.kind {
            change(&mut parts.lock());
        }
        self
    }

    fn part<R>(&self, read: impl FnOnce(&ModalParts) -> R) -> Option<R> {
        match &self.inner.core.kind {
            Kind::Modal(parts) => Some(read(&parts.lock())),
            _ => None,
        }
    }

    /// Sets the title, up to 45 characters.
    #[must_use]
    pub fn title(self, title: impl Into<String>) -> Self {
        self.change(|parts| parts.title = Some(title.into()))
    }

    /// Sets the ID that Discord sends back, up to 100 characters. It is random by default.
    #[must_use]
    pub fn custom_id(self, custom_id: impl Into<String>) -> Self {
        self.change(|parts| parts.custom_id = custom_id.into())
    }

    /// The title.
    pub fn get_title(&self) -> Option<String> {
        self.part(|parts| parts.title.clone()).flatten()
    }

    /// The ID that Discord sends back.
    pub fn get_custom_id(&self) -> String {
        self.part(|parts| parts.custom_id.clone()).unwrap_or_default()
    }

    /// Converts to Discord's JSON. An error if there is no title.
    pub fn to_dict(&self) -> Result<Value> {
        self.any.0.to_modal()
    }
}

/// Things that can be passed as the `view` of a message. `None` removes the view when editing.
///
/// Inside a callback, `self.view()` is the current view.
pub trait IntoView {
    /// Gets the view.
    fn into_view(self) -> Option<AnyView>;
}
impl IntoView for AnyView {
    fn into_view(self) -> Option<AnyView> {
        Some(self)
    }
}
impl IntoView for &AnyView {
    fn into_view(self) -> Option<AnyView> {
        Some(self.clone())
    }
}
impl IntoView for Option<AnyView> {
    fn into_view(self) -> Option<AnyView> {
        self
    }
}
