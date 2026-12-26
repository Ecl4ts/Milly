//! What all components have in common.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, Weak};

use serde_json::Value;

use super::view::{AnyView, ErasedView};
use crate::Interaction;
use crate::enums::ComponentType;
use crate::errors::{Error, Result};
use crate::interactions::InteractionData;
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
    pub(crate) callback: RwLock<Option<ItemCallback>>,
    pub(crate) check: RwLock<Option<ItemCheck>>,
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
        !self.is_dispatchable() || *self.0.common().provided_custom_id.lock()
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
        for child in self.children() {
            out.push(child.clone());
            out.extend(child.walk_children());
        }
        out
    }

    pub(crate) fn set_view(&self, view: Option<Weak<dyn ErasedView>>) {
        self.0.common().view.write().clone_from(&view);
        for child in self.children() {
            child.set_view(view.clone());
        }
    }

    pub(crate) fn to_component_dict(&self) -> Value {
        let mut dict = self.read(|c| c.to_dict());
        if let Some(id) = self.id() {
            dict["id"] = id.into();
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
impl<T: IntoItem + Clone> IntoItem for &T {
    fn into_item(self) -> Item {
        self.clone().into_item()
    }
}

/// Lets view callbacks take an item as its own type.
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

            #[doc(hidden)]
            #[must_use]
            pub fn __named(self, name: &'static str) -> Self {
                *self.0.common.name.lock() = Some(name);
                self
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

        impl $crate::ui::IntoItem for $name {
            fn into_item(self) -> $crate::ui::Item {
                $crate::ui::Item(self.0)
            }
        }
        impl $crate::ui::FromItem for $name {
            fn from_item(item: &$crate::ui::Item) -> $crate::Result<Self> {
                item.downcast().map(Self).ok_or_else(|| $crate::ui::item::wrong_type(item, stringify!($name)))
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
