//! What all components have in common.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, Weak};

use serde_json::Value;

use super::view::{AnyView, ErasedView};
use crate::Interaction;
use crate::components;
use crate::enums::ComponentType;
use crate::errors::{Error, Result};
use crate::interactions::{InteractionData, SubmittedComponent};
use crate::internal::{BoxFuture, Mutex, RwLock};

/// What differs between components: the changeable settings of a button, a select menu and so on.
pub(crate) trait Component: Send + 'static {
    fn type_(&self) -> ComponentType;
    /// The JSON of the component, without the numeric `id`.
    fn to_dict(&self) -> Value;
    fn custom_id(&self) -> Option<&str> {
        None
    }
    /// How many of the five columns of a row it takes up.
    fn width(&self) -> u8 {
        1
    }
    /// Whether it needs a layout view.
    fn is_v2(&self) -> bool {
        false
    }
    /// Whether using it causes an interaction.
    fn is_dispatchable(&self) -> bool {
        false
    }
    /// Takes over the values of an interaction before the callback runs.
    fn refresh_state(&mut self, _interaction: &Interaction, _data: &InteractionData) {}
    /// Takes over what was entered in a modal.
    fn handle_submit(&mut self, _: &Interaction, _: &InteractionData, _submitted: &SubmittedComponent) {}
    /// Takes over the settings of an edited message.
    fn refresh_component(&mut self, _component: &components::Component) {}
    /// How many characters of text it shows, which a message limits.
    fn content_length(&self) -> usize {
        0
    }
}

pub(crate) type ItemCallback = Arc<dyn Fn(Interaction) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub(crate) type ItemCheck = Arc<dyn Fn(Interaction) -> BoxFuture<'static, Result<bool>> + Send + Sync>;

/// Shared by every clone of an item. `C` is unsized when the type of the component does not matter.
pub(crate) struct Inner<C: ?Sized> {
    pub(crate) common: Common,
    pub(crate) component: Mutex<C>,
}

#[derive(Default)]
pub(crate) struct Common {
    /// The name of the view's function or field, for finding the item again.
    pub(crate) name: Mutex<Option<&'static str>>,
    pub(crate) id: Mutex<Option<i32>>,
    pub(crate) row: Mutex<Option<u8>>,
    /// Where the view put the item.
    pub(crate) rendered_row: Mutex<Option<u8>>,
    /// Whether the custom ID was chosen and not generated, which persistent views need.
    pub(crate) provided_custom_id: Mutex<bool>,
    pub(crate) view: RwLock<Option<Weak<dyn ErasedView>>>,
    pub(crate) parent: RwLock<Option<Weak<dyn AnyItem>>>,
    pub(crate) children: RwLock<Vec<Item>>,
    /// The accessory of a section, or the component of a label.
    pub(crate) accessory: RwLock<Option<Item>>,
    pub(crate) callback: RwLock<Option<ItemCallback>>,
    pub(crate) check: RwLock<Option<ItemCheck>>,
    /// Set if the custom ID decides which type handles the item.
    pub(crate) dynamic: RwLock<Option<Arc<super::dynamic::Dynamic>>>,
}

/// An item whose component type is not known at compile time.
pub(crate) trait AnyItem: Any + Send + Sync {
    fn common(&self) -> &Common;
    fn with(&self, read: &mut dyn FnMut(&mut dyn Component));
}

impl<C: Component> AnyItem for Inner<C> {
    fn common(&self) -> &Common {
        &self.common
    }
    fn with(&self, read: &mut dyn FnMut(&mut dyn Component)) {
        read(&mut *self.component.lock());
    }
}

/// Any component of a view. Cloning it is cheap, and clones are the same item.
#[derive(Clone)]
pub struct Item(pub(crate) Arc<dyn AnyItem>);

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Item {}

impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Item type={:?} row={:?} id={:?}>", self.type_(), self.row(), self.id())
    }
}

impl Item {
    pub(crate) fn read<T>(&self, read: impl FnOnce(&mut dyn Component) -> T) -> T {
        let (mut read, mut out) = (Some(read), None);
        self.0.with(&mut |component| out = read.take().map(|read| read(component)));
        match out {
            Some(value) => value,
            None => unreachable!("`with` always calls back exactly once"),
        }
    }

    /// Turns the item back into its concrete type.
    pub(crate) fn downcast<C: Component>(&self) -> Option<Arc<Inner<C>>> {
        let any: Arc<dyn Any + Send + Sync> = self.0.clone();
        any.downcast().ok()
    }

    /// The type of the component.
    pub fn type_(&self) -> ComponentType {
        self.read(|c| c.type_())
    }

    /// The custom ID, for components that have one.
    pub fn custom_id(&self) -> Option<String> {
        self.read(|c| c.custom_id().map(str::to_owned))
    }

    /// How many of the five columns of a row the item takes up.
    pub fn width(&self) -> u8 {
        self.read(|c| c.width())
    }

    /// Whether using the item causes an interaction.
    pub fn is_dispatchable(&self) -> bool {
        self.read(|c| c.is_dispatchable())
    }

    /// Whether the item keeps working after a restart, which needs a custom ID that you chose.
    pub fn is_persistent(&self) -> bool {
        !self.is_dispatchable()
            || self.0.common().dynamic.read().is_some()
            || *self.0.common().provided_custom_id.lock()
    }

    pub(crate) fn is_v2(&self) -> bool {
        self.read(|c| c.is_v2())
    }

    /// The name of the function or field that the item comes from.
    pub fn name(&self) -> Option<&'static str> {
        *self.0.common().name.lock()
    }

    /// The row the item was asked to be in.
    pub fn row(&self) -> Option<u8> {
        *self.0.common().row.lock()
    }

    /// The number that identifies the item in its message.
    pub fn id(&self) -> Option<i32> {
        *self.0.common().id.lock()
    }

    /// The view the item belongs to.
    pub fn view(&self) -> Option<AnyView> {
        self.0.common().view.read().as_ref()?.upgrade().map(AnyView)
    }

    /// The item that contains this one.
    pub fn parent(&self) -> Option<Self> {
        self.0.common().parent.read().as_ref()?.upgrade().map(Self)
    }

    /// The items inside this one.
    pub fn children(&self) -> Vec<Self> {
        self.0.common().children.read().clone()
    }

    /// This item's children, their children and so on.
    pub fn walk_children(&self) -> Vec<Self> {
        let mut out = Vec::new();
        for child in self.nested() {
            out.push(child.clone());
            out.extend(child.walk_children());
        }
        out
    }

    /// The children and the accessory.
    fn nested(&self) -> Vec<Self> {
        let mut out = self.children();
        out.extend(self.accessory());
        out
    }

    pub(crate) fn accessory(&self) -> Option<Self> {
        self.0.common().accessory.read().clone()
    }

    pub(crate) fn content_length(&self) -> usize {
        self.read(|c| c.content_length())
    }

    pub(crate) fn set_view(&self, view: Option<Weak<dyn ErasedView>>) {
        self.0.common().view.write().clone_from(&view);
        for child in self.nested() {
            child.set_view(view.clone());
        }
    }

    /// Makes this item the one that contains `child`.
    fn adopt(&self, child: &Self) {
        *child.0.common().parent.write() = Some(Arc::downgrade(&self.0));
        child.set_view(self.0.common().view.read().clone());
    }

    fn disown(&self) {
        *self.0.common().parent.write() = None;
        self.set_view(None);
    }

    /// Puts an item inside this one, checking the limits of the layout view that both end up in.
    pub(crate) fn push(&self, child: Self) -> Result<()> {
        let children = self.children();
        match self.type_() {
            ComponentType::ActionRow if children.iter().map(Self::width).sum::<u8>() + child.width() > 5 => {
                return Err(Error::value("maximum number of children exceeded"));
            }
            ComponentType::Section if children.len() >= 3 => {
                return Err(Error::value("maximum number of children exceeded (3)"));
            }
            _ => {}
        }
        if let Some(view) = self.view() {
            view.0.core().check_space(&child)?;
        }
        self.0.common().children.write().push(child.clone());
        self.adopt(&child);
        Ok(())
    }

    pub(crate) fn set_accessory(&self, accessory: Self) {
        let old = self.0.common().accessory.write().replace(accessory.clone());
        if let Some(old) = old {
            old.disown();
        }
        self.adopt(&accessory);
    }

    pub(crate) fn remove(&self, child: &Self) {
        let mut children = self.0.common().children.write();
        let before = children.len();
        children.retain(|c| c != child);
        if children.len() != before {
            drop(children);
            child.disown();
        }
    }

    /// Puts another item in the place of a child or the accessory.
    pub(crate) fn swap(&self, old: &Self, new: &Self) {
        for child in self.0.common().children.write().iter_mut().filter(|child| *child == old) {
            *child = new.clone();
        }
        let mut accessory = self.0.common().accessory.write();
        if accessory.as_ref() == Some(old) {
            *accessory = Some(new.clone());
        }
        drop(accessory);
        self.adopt(new);
    }

    pub(crate) fn clear(&self) {
        let children = std::mem::take(&mut *self.0.common().children.write());
        for child in children {
            child.disown();
        }
    }

    /// Converts to Discord's JSON.
    pub fn to_component_dict(&self) -> Value {
        let mut dict = self.read(|c| c.to_dict());
        if let Some(id) = self.id() {
            dict["id"] = id.into();
        }
        let children = || self.children().iter().map(Self::to_component_dict).collect::<Vec<_>>();
        let accessory = || self.accessory().map(|item| item.to_component_dict());
        match self.type_() {
            ComponentType::ActionRow | ComponentType::Container => dict["components"] = children().into(),
            ComponentType::Section => {
                dict["components"] = children().into();
                dict["accessory"] = accessory().into();
            }
            ComponentType::Label => dict["component"] = accessory().into(),
            _ => {}
        }
        dict
    }

    pub(crate) fn refresh_state(&self, interaction: &Interaction) {
        if let Some(data) = &interaction.data {
            self.read(|c| c.refresh_state(interaction, data));
        }
    }

    /// Runs the check of the item and of everything it is inside.
    pub(crate) async fn run_checks(&self, interaction: &Interaction) -> Result<bool> {
        let mut item = Some(self.clone());
        while let Some(current) = item {
            let check = current.0.common().check.read().clone();
            if let Some(check) = check
                && !check(interaction.clone()).await?
            {
                return Ok(false);
            }
            item = current.parent();
        }
        Ok(true)
    }

    /// Runs the item's callback, as if it had been used.
    pub async fn callback(&self, interaction: Interaction) -> Result<()> {
        let callback = self.0.common().callback.read().clone();
        match callback {
            Some(callback) => callback(interaction).await,
            None => Ok(()),
        }
    }
}

/// Things that can be added to a view.
pub trait IntoItem {
    /// Gets the item.
    fn into_item(self) -> Item;
}
impl IntoItem for Item {
    fn into_item(self) -> Item {
        self
    }
}
impl IntoItem for &Item {
    fn into_item(self) -> Item {
        self.clone()
    }
}

/// Several things that can be put in a component: a tuple of up to twelve items, a list of items, one item, or
/// `()` for nothing.
#[diagnostic::on_unimplemented(message = "`{Self}` is not an item or a tuple or list of items")]
pub trait IntoItems {
    /// Gets the items.
    fn into_items(self) -> Vec<Item>;
}
impl<T: IntoItem> IntoItems for T {
    fn into_items(self) -> Vec<Item> {
        vec![self.into_item()]
    }
}
impl<T: IntoItem> IntoItems for Vec<T> {
    fn into_items(self) -> Vec<Item> {
        self.into_iter().map(T::into_item).collect()
    }
}
impl<T: IntoItem, const N: usize> IntoItems for [T; N] {
    fn into_items(self) -> Vec<Item> {
        self.into_iter().map(T::into_item).collect()
    }
}
macro_rules! tuples {
    ($($name:ident)*) => {
        impl<$($name: IntoItem),*> IntoItems for ($($name,)*) {
            #[allow(non_snake_case, reason = "the type parameters double as variables")]
            fn into_items(self) -> Vec<Item> {
                let ($($name,)*) = self;
                vec![$($name.into_item()),*]
            }
        }
        tuples!(@next $($name)*);
    };
    (@next) => {};
    (@next $first:ident $($rest:ident)*) => { tuples!($($rest)*); };
}
tuples!(A B C D E F G H I J K L);

/// An item type that a field with `#[item]` can have. The name is that of the field.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an item",
    note = "a field with `#[item]` has a type from `discord::ui`, such as `TextInput`"
)]
pub trait NamedItem: IntoItem + Clone {
    fn named(self, name: &'static str) -> Self;
}

/// Turns an [`Item`] back into its own type, such as `TextInput::from_item(&item)`.
///
/// It also lets view callbacks take an item as its own type.
#[diagnostic::on_unimplemented(message = "`{Self}` is not an item that a callback can receive")]
pub trait FromItem: Sized {
    /// Converts the item, failing if it is of another type.
    fn from_item(item: &Item) -> Result<Self>;
}
impl FromItem for Item {
    fn from_item(item: &Item) -> Result<Self> {
        Ok(item.clone())
    }
}

pub(crate) fn wrong_type(item: &Item, wanted: &str) -> Error {
    Error::type_(format!("a callback wants a {wanted} but its item is a {}", item.type_()))
}

/// A random custom ID, like `os.urandom(16).hex()`.
pub(crate) fn random_id() -> String {
    format!("{:032x}", fastrand::u128(..))
}

/// Gives a component type the methods that every item has. The type is a tuple struct around
/// `Arc<Inner<State>>`.
macro_rules! item_methods {
    ($name:ident($state:ty)) => {
        $crate::ui::item::item_methods!($name($state), |_item| true);
    };
    // The condition tells apart types that share a state.
    ($name:ident($state:ty), |$item:ident| $matches:expr) => {
        impl $name {
            pub(crate) fn from_component(component: $state) -> Self {
                Self(::std::sync::Arc::new($crate::ui::item::Inner {
                    common: Default::default(),
                    component: $crate::internal::Mutex::new(component),
                }))
            }

            /// The item without its type.
            pub fn item(&self) -> $crate::ui::Item {
                $crate::ui::Item(self.0.clone())
            }

            /// Sets the row, from 0 to 4. Without it, the first row with enough space is used.
            ///
            /// # Panics
            ///
            /// Panics if the row is greater than 4, where discord.py raises `ValueError`.
            #[track_caller]
            #[must_use]
            pub fn row(self, row: u8) -> Self {
                assert!(row < 5, "row cannot be negative or greater than or equal to 5");
                *self.0.common.row.lock() = Some(row);
                self
            }

            /// Sets the number that identifies the item in its message.
            #[must_use]
            pub fn id(self, id: i32) -> Self {
                *self.0.common.id.lock() = Some(id);
                self
            }

            /// The number that identifies the item in its message, if it was set or came from Discord.
            pub fn get_id(&self) -> Option<i32> {
                *self.0.common.id.lock()
            }

            /// The row that was asked for.
            pub fn get_row(&self) -> Option<u8> {
                *self.0.common.row.lock()
            }

            /// Only lets interactions through for which this returns true.
            #[must_use]
            pub fn interaction_check<Fut>(
                self,
                check: impl Fn($crate::Interaction) -> Fut + Send + Sync + 'static,
            ) -> Self
            where
                Fut: Future<Output = $crate::Result<bool>> + Send + 'static,
            {
                *self.0.common.check.write() = Some(::std::sync::Arc::new(move |i| Box::pin(check(i))));
                self
            }

            /// The view the item belongs to.
            pub fn view(&self) -> Option<$crate::ui::AnyView> {
                self.item().view()
            }
        }

        impl $crate::ui::item::NamedItem for $name {
            fn named(self, name: &'static str) -> Self {
                *self.0.common.name.lock() = Some(name);
                self
            }
        }
        impl $crate::ui::IntoItem for $name {
            fn into_item(self) -> $crate::ui::Item {
                $crate::ui::Item(self.0)
            }
        }
        impl $crate::ui::IntoItem for &$name {
            fn into_item(self) -> $crate::ui::Item {
                self.item()
            }
        }
        impl $crate::ui::FromItem for $name {
            fn from_item(item: &$crate::ui::Item) -> $crate::Result<Self> {
                let $item = item;
                let found = if $matches { item.downcast() } else { None };
                found.map(Self).ok_or_else(|| $crate::ui::item::wrong_type(item, stringify!($name)))
            }
        }
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                ::std::sync::Arc::ptr_eq(&self.0, &other.0)
            }
        }
        impl Eq for $name {}
    };
}
pub(crate) use item_methods;

/// Declares the settings of a component: a chained method, a getter and a setter for each.
///
/// `plain` takes the type itself, `into` what converts to it, `nullable` an optional value and `custom_id` the
/// custom ID, which persistent views need to know about.
macro_rules! item_fields {
    ($name:ident { $($(#[$doc:meta])* $kind:ident $field:ident / $get:ident / $set:ident: $ty:ty = $($path:ident).+;)* }) => {
        impl $name {
            $(
                $crate::ui::item::item_fields!(@$kind [$(#[$doc])*] $field $get $set [$ty] [$($path).+]);
            )*
        }
    };
    (@plain $($rest:tt)*) => { $crate::ui::item::item_fields!(@emit [] [] $($rest)*); };
    (@into $($rest:tt)*) => { $crate::ui::item::item_fields!(@emit [into] [] $($rest)*); };
    (@nullable $($rest:tt)*) => { $crate::ui::item::item_fields!(@emit [nullable] [] $($rest)*); };
    (@custom_id $($rest:tt)*) => { $crate::ui::item::item_fields!(@emit [into] [provided] $($rest)*); };
    (@param [] $ty:ty) => { $ty };
    (@param [into] $ty:ty) => { impl Into<$ty> };
    (@param [nullable] $ty:ty) => { impl $crate::utils::IntoNullable<$ty> };
    (@out [nullable] $ty:ty) => { Option<$ty> };
    (@out [$($how:ident)?] $ty:ty) => { $ty };
    (@value [] $value:ident) => { $value };
    (@value [into] $value:ident) => { $value.into() };
    (@value [nullable] $value:ident) => { $value.into_nullable() };
    (@mark [] $item:ident) => {};
    (@mark [provided] $item:ident) => { *$item.0.common.provided_custom_id.lock() = true; };
    (@emit $how:tt $mark:tt [$($doc:tt)*] $field:ident $get:ident $set:ident [$ty:ty] [$($path:ident).+]) => {
        $($doc)*
        #[must_use]
        pub fn $field(self, value: $crate::ui::item::item_fields!(@param $how $ty)) -> Self {
            self.$set(value);
            self
        }

        #[doc = concat!("The current value of [`", stringify!($field), "`](Self::", stringify!($field), ").")]
        pub fn $get(&self) -> $crate::ui::item::item_fields!(@out $how $ty) {
            self.0.component.lock().$($path).+.clone()
        }

        #[doc = concat!("Changes [`", stringify!($field), "`](Self::", stringify!($field),
            ") of an existing item. If it was already sent, edit the message to show it.")]
        pub fn $set(&self, value: $crate::ui::item::item_fields!(@param $how $ty)) {
            let value = $crate::ui::item::item_fields!(@value $how value);
            self.0.component.lock().$($path).+ = value;
            $crate::ui::item::item_fields!(@mark $mark self);
        }
    };
}
pub(crate) use item_fields;

/// Gives an item type the `callback` method.
macro_rules! item_callback {
    ($name:ident) => {
        impl $name {
            /// Sets what happens when the item is used.
            #[must_use]
            pub fn callback<Fut>(
                self,
                callback: impl Fn($crate::Interaction) -> Fut + Send + Sync + 'static,
            ) -> Self
            where
                Fut: Future<Output = $crate::Result<()>> + Send + 'static,
            {
                *self.0.common.callback.write() = Some(::std::sync::Arc::new(move |i| Box::pin(callback(i))));
                self
            }

            /// Like [`Self::callback`], but also gives the item to the closure, as `self` in a subclass of
            /// discord.py's item. `item.view()` is the view it is in. A closure that captures the item or its
            /// view instead would keep both in memory for good.
            #[must_use]
            pub fn callback_with_self<Fut>(
                self,
                callback: impl Fn(Self, $crate::Interaction) -> Fut + Send + Sync + 'static,
            ) -> Self
            where
                Fut: Future<Output = $crate::Result<()>> + Send + 'static,
            {
                let item = ::std::sync::Arc::downgrade(&self.0);
                self.callback(move |interaction| {
                    let running = item.upgrade().map(|item| callback(Self(item), interaction));
                    async move {
                        match running {
                            Some(running) => running.await,
                            None => Ok(()),
                        }
                    }
                })
            }
        }
    };
}
pub(crate) use item_callback;
