//! Items that are found by a pattern in their custom ID, ported from `discord.ui.DynamicItem`.

use std::any::{TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::ops::Index;
use std::sync::Arc;

use regex_lite::Regex;

use super::item::{FromItem, IntoItem, Item};
use super::view::{AnyView, LayoutView, View};
use crate::Interaction;
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, Mutex};

/// The parts of a custom ID that matched the groups of [`DynamicItem::TEMPLATE`], like `re.Match`.
///
/// `match_["id"]` and `match_[1]` panic if there is no such group; [`Self::get`] does not.
#[derive(Clone, Debug)]
pub struct Match {
    /// By number; 0 is the whole custom ID.
    groups: Vec<Option<String>>,
    names: Vec<Option<String>>,
}

impl Match {
    fn new(pattern: &Regex, custom_id: &str) -> Option<Self> {
        let captures = pattern.captures(custom_id)?;
        Some(Self {
            groups: captures.iter().map(|group| Some(group?.as_str().to_owned())).collect(),
            names: pattern.capture_names().map(|name| name.map(str::to_owned)).collect(),
        })
    }

    /// The text of a named group. `None` if the pattern has no such group or it took no part in the match.
    pub fn get(&self, name: &str) -> Option<&str> {
        let index = self.names.iter().position(|group| group.as_deref() == Some(name))?;
        self.groups[index].as_deref()
    }
}

impl Index<&str> for Match {
    type Output = str;
    fn index(&self, name: &str) -> &str {
        self.get(name).unwrap_or_else(|| panic!("no such group: {name}"))
    }
}

impl Index<usize> for Match {
    type Output = str;
    fn index(&self, group: usize) -> &str {
        self.groups.get(group).and_then(Option::as_deref).unwrap_or_else(|| panic!("no such group: {group}"))
    }
}

/// An item whose custom ID carries its state, so that one type handles any number of items and keeps
/// working after a restart.
///
/// When an item is used whose whole custom ID matches [`Self::TEMPLATE`], the state is created again with
/// [`Self::from_custom_id`] and then receives [`Self::callback`]. Register the type with
/// [`Client::add_dynamic_items`](crate::Client::add_dynamic_items).
///
/// ```
/// use discord::prelude::*;
/// use discord::ui::{DynamicItem, Match};
///
/// struct Greet {
///     item: Button,
///     user_id: u64,
/// }
///
/// impl Greet {
///     fn new(user_id: u64) -> Self {
///         let item = Button::new().label("Say hi").custom_id(format!("greet:{user_id}"));
///         Self { item, user_id }
///     }
/// }
///
/// impl DynamicItem for Greet {
///     type Item = Button;
///     const TEMPLATE: &'static str = r"greet:(?P<id>[0-9]+)";
///
///     fn item(&self) -> Button {
///         self.item.clone()
///     }
///     async fn from_custom_id(_: Interaction, item: Button, match_: Match) -> discord::Result<Self> {
///         Ok(Self { item, user_id: match_["id"].parse()? })
///     }
///     async fn callback(&mut self, interaction: Interaction) -> discord::Result<()> {
///         interaction.response.send_message(format!("Hi, <@{}>!", self.user_id)).await?;
///         Ok(())
///     }
/// }
///
/// # async fn f(bot: Bot, channel: discord::TextChannel) -> discord::Result<()> {
/// bot.add_dynamic_items::<Greet>();
///
/// let view = View::new(());
/// view.add_item(Greet::new(80088516616269824))?;
/// channel.send("Press this").view(&view).await?;
/// # Ok(()) }
/// ```
///
/// # Panics
///
/// Adding a dynamic item to a view panics if the template is not a valid pattern, if the item cannot
/// be used (a link button), or if its custom ID does not match the template. discord.py raises
/// `TypeError` and `ValueError`.
pub trait DynamicItem: Sized + Send + Sync + 'static {
    /// The type of the item that is shown.
    type Item: IntoItem + FromItem + Send;

    /// The pattern of the custom ID, in the syntax of the [`regex-lite`](https://docs.rs/regex-lite) crate,
    /// which is Python's without look-around and back-references.
    const TEMPLATE: &'static str;

    /// The item that is shown.
    fn item(&self) -> Self::Item;

    /// Creates the state again from a custom ID. `item` is the item as it is in the message. Errors are
    /// logged and otherwise ignored.
    fn from_custom_id(
        interaction: Interaction,
        item: Self::Item,
        match_: Match,
    ) -> impl Future<Output = Result<Self>> + Send;

    /// Called when the item is used. Errors are logged and otherwise ignored, because there is no view
    /// that could handle them.
    ///
    /// `self.item().view()` is a view made from the message, for editing it.
    fn callback(&mut self, _interaction: Interaction) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    /// Decides whether [`Self::callback`] runs. An error counts as `false`.
    fn interaction_check(&mut self, _interaction: Interaction) -> impl Future<Output = Result<bool>> + Send {
        async { Ok(true) }
    }
}

type Run = fn(Interaction, AnyView, Item, Match) -> BoxFuture<'static, ()>;

/// A type of dynamic item, as the view store sees it.
pub(crate) struct Dynamic {
    pattern: Regex,
    run: Run,
}

impl fmt::Debug for Dynamic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Dynamic({})", self.pattern.as_str())
    }
}

/// Compiled patterns, so that a view with many dynamic items compiles each only once.
static COMPILED: Mutex<Option<HashMap<TypeId, Arc<Dynamic>>>> = Mutex::new(None);

impl Dynamic {
    #[track_caller]
    pub(crate) fn of<T: DynamicItem>() -> Arc<Self> {
        let mut compiled = COMPILED.lock();
        let compiled = compiled.get_or_insert_default();
        if let Some(found) = compiled.get(&TypeId::of::<T>()) {
            return found.clone();
        }
        let pattern = Regex::new(&format!("^(?:{})$", T::TEMPLATE))
            .unwrap_or_else(|error| panic!("the template of {} is not valid: {error}", type_name::<T>()));
        let dynamic = Arc::new(Self { pattern, run: run::<T> });
        compiled.insert(TypeId::of::<T>(), dynamic.clone());
        dynamic
    }

    /// Handles an interaction with an item in the message, if its custom ID matches.
    pub(crate) fn dispatch(&self, custom_id: &str, interaction: &Interaction) {
        let Some(match_) = Match::new(&self.pattern, custom_id) else { return };
        let (interaction, custom_id, run) = (interaction.clone(), custom_id.to_owned(), self.run);
        tokio::spawn(async move {
            let Some(message) = &interaction.message else { return };
            let view = if message.flags().components_v2 {
                LayoutView::from_message(message).map(|view| (*view).clone())
            } else {
                View::from_message(message).map(|view| (*view).clone())
            };
            let view = match view {
                Ok(view) => view,
                Err(error) => return log::error!("Ignoring exception in a dynamic item: {error:?}"),
            };
            view.set_timeout(None);
            let kind = interaction.data.as_ref().and_then(|data| data.component_type);
            let base = view.walk_children().into_iter().find(|item| {
                Some(item.type_()) == kind && item.custom_id().as_deref() == Some(custom_id.as_str())
            });
            if let Some(base) = base {
                run(interaction, view, base, match_).await;
            }
        });
    }
}

fn run<T: DynamicItem>(
    interaction: Interaction,
    view: AnyView,
    base: Item,
    match_: Match,
) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        let name = type_name::<T>();
        let created =
            async { T::from_custom_id(interaction.clone(), T::Item::from_item(&base)?, match_).await };
        let mut this = match guarded(created).await {
            Ok(this) => this,
            Err(error) => {
                return log::error!("Ignoring exception in dynamic item creation for {name}: {error:?}");
            }
        };
        let item = this.item().into_item();
        view.swap_item(&base, &item);
        item.refresh_state(&interaction);
        if !guarded(this.interaction_check(interaction.clone())).await.unwrap_or(false) {
            return;
        }
        if let Err(error) = guarded(this.callback(interaction)).await {
            log::error!("Ignoring exception in dynamic item callback for {name}: {error:?}");
        }
    })
}

impl<T: DynamicItem> IntoItem for T {
    #[track_caller]
    fn into_item(self) -> Item {
        let (item, dynamic) = (self.item().into_item(), Dynamic::of::<T>());
        let check = || {
            if !item.is_dispatchable() {
                return Err(Error::type_("item must be dispatchable, e.g. not a URL button"));
            }
            let custom_id = item.custom_id().unwrap_or_default();
            if !dynamic.pattern.is_match(&custom_id) {
                let template = T::TEMPLATE;
                let message = format!("item custom_id {custom_id:?} must match the template {template:?}");
                return Err(Error::value(message));
            }
            Ok(())
        };
        if let Err(error) = check() {
            panic!("{}: {error}", type_name::<T>());
        }
        *item.0.common().dynamic.write() = Some(dynamic);
        item
    }
}
