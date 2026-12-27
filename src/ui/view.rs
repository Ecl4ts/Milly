//! Views.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{RwLock as AsyncRwLock, RwLockReadGuard, RwLockWriteGuard, watch};
use tokio::time::Instant;

use super::item::{IntoItem, Item};
use crate::Interaction;
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, Mutex, RwLock};
use crate::state::State;

/// How long a callback waits for its turn. Discord drops interactions that get no response within
/// three seconds, so waiting any longer would be pointless.
const PATIENCE: Duration = Duration::from_millis(2500);

/// A view of any type, as messages and the dispatcher see it.
pub(crate) trait ErasedView: Send + Sync {
    fn core(&self) -> &Core;
    /// The `components` of the message payload.
    fn to_components(&self) -> Vec<Value>;
    /// The payload for showing a modal, or `None` for other views.
    fn to_modal(&self) -> Option<Value> {
        None
    }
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

/// The part of a view that does not depend on its type.
pub(crate) struct Core {
    pub(crate) id: String,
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
    fn new(timeout: Option<Duration>) -> Self {
        Self {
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
        self.0.core().add_to_row(&item)?;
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
}
type Callback<T> = fn(Arc<ViewCore<T>>, Interaction, Item) -> BoxFuture<'static, Result<()>>;

impl<T: ViewState> ItemDef<T> {
    #[doc(hidden)]
    pub fn new(item: impl IntoItem, callback: Callback<T>) -> Self {
        Self { item: item.into_item(), callback }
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
    fn __timeout() -> Option<Duration> {
        Some(Duration::from_secs(180))
    }
    #[doc(hidden)]
    fn __items() -> Vec<ItemDef<Self>> {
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
        let rows = (0..5).map(|row| {
            let row = children.iter().filter(|item| *item.0.common().rendered_row.lock() == Some(row));
            row.map(Item::to_component_dict).collect::<Vec<_>>()
        });
        rows.filter(|row| !row.is_empty()).map(|row| json!({ "type": 1, "components": row })).collect()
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
pub struct View<T: ViewState = ()> {
    inner: Arc<ViewCore<T>>,
    any: AnyView,
}

impl<T: ViewState> Clone for View<T> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), any: self.any.clone() }
    }
}

impl<T: ViewState> std::ops::Deref for View<T> {
    type Target = AnyView;
    fn deref(&self) -> &AnyView {
        &self.any
    }
}

impl<T: ViewState> fmt::Debug for View<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.any.fmt(f)
    }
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
        let inner = Self::register(Arc::new(ViewCore {
            core: Core::new(T::__timeout()),
            address: (0, TypeId::of::<T>()),
            state: AsyncRwLock::new(state),
        }));
        let any = AnyView(inner.clone());
        let view = Self { inner, any };
        for ItemDef { item, callback } in T::__items() {
            let (core, this) = (Arc::downgrade(&view.inner), item.0.clone());
            let this = Arc::downgrade(&this);
            *item.0.common().callback.write() =
                Some(Arc::new(move |interaction| match (core.upgrade(), this.upgrade()) {
                    (Some(core), Some(item)) => callback(core, interaction, Item(item)),
                    _ => Box::pin(async { Ok(()) }),
                }));
            if let Err(error) = view.add_item(item) {
                panic!("{}: {error}", std::any::type_name::<T>());
            }
        }
        view
    }

    /// Notes where the state ended up in memory.
    fn register(mut inner: Arc<ViewCore<T>>) -> Arc<ViewCore<T>> {
        if let Some(core) = Arc::get_mut(&mut inner) {
            core.address = address(core.state.get_mut());
        }
        let erased: Arc<dyn ErasedView> = inner.clone();
        VIEWS.lock().insert(inner.address, Arc::downgrade(&erased));
        inner
    }

    /// The state, for reading. Callbacks with `&mut self` wait until the result is dropped, so do not
    /// keep it across [`wait`](AnyView::wait).
    pub async fn state(&self) -> RwLockReadGuard<'_, T> {
        self.inner.state.read().await
    }

    /// The state, for changing it from outside of a callback.
    pub async fn state_mut(&self) -> RwLockWriteGuard<'_, T> {
        self.inner.state.write().await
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
impl<T: ViewState> IntoView for View<T> {
    fn into_view(self) -> Option<AnyView> {
        Some(self.any)
    }
}
impl<T: ViewState> IntoView for &View<T> {
    fn into_view(self) -> Option<AnyView> {
        Some(self.any.clone())
    }
}
