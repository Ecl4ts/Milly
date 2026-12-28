//! What every item and view has in common: its payload, its children and its hooks.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use discord::prelude::*;
use discord::ui::{
    ActionRow, ChannelSelect, Checkbox, CheckboxGroup, Container, DynamicItem, File, FileUpload, FromItem,
    IntoItem, Item, Label, LayoutView, Match, MediaGallery, MentionableSelect, Modal, RadioGroup, RoleSelect,
    Section, Select, Separator, TextDisplay, TextInput, Thumbnail, UserSelect, ViewState,
};
use discord::{CheckboxGroupOption, MediaGalleryItem, RadioGroupOption, SelectOption};
use discord_mock::data;
use serde_json::{Value, json};

const SOON: Duration = Duration::from_secs(10);

struct Roll(Button);

impl DynamicItem for Roll {
    type Item = Button;
    const TEMPLATE: &'static str = "roll:([0-9]+)";

    fn item(&self) -> Button {
        self.0.clone()
    }
    async fn from_custom_id(_: Interaction, item: Button, _: Match) -> discord::Result<Self> {
        Ok(Self(item))
    }
}

#[tokio::test]
async fn items_have_a_payload_and_convert_back_to_their_type() {
    /// Sends the item through `Item` and back, and compares what it says about itself.
    fn check<T: FromItem + IntoItem>(item: T, dispatchable: bool, payload: Value) {
        let item: Item = item.into_item();
        assert_eq!(item.to_component_dict(), payload);
        assert_eq!(item.is_dispatchable(), dispatchable, "{item:?}");
        let same = T::from_item(&item).unwrap().into_item();
        assert_eq!(same, item, "from_item gives the same item, not a copy");
        let other = if payload["type"] == 10 {
            Separator::new().into_item()
        } else {
            TextDisplay::new("x").into_item()
        };
        assert!(matches!(T::from_item(&other), Err(discord::Error::TypeError(_))));
    }

    let button = json!({"type": 2, "style": 2, "disabled": false, "label": "B", "custom_id": "b"});
    check(Button::new().label("B").custom_id("b"), true, button.clone());
    assert!(!Button::new().url("https://x.y").item().is_dispatchable(), "links send no interaction");
    let row = json!({"type": 1, "components": [button]});
    check(ActionRow::new(Button::new().label("B").custom_id("b")), false, row);

    let select = |kind: u8| {
        json!({"type": kind, "custom_id": "s", "min_values": 1, "max_values": 1, "disabled": false,
               "required": false})
    };
    let mut text = select(3);
    text["options"] = json!([{"label": "a", "value": "a", "default": false}]);
    text["required"] = json!(true);
    let menu = Select::new().custom_id("s");
    menu.append_option(SelectOption::new("a")).unwrap();
    assert!(menu.values().is_empty());
    check(menu, true, text);
    let users = UserSelect::new().custom_id("s");
    assert!(users.values().is_empty());
    check(users, true, select(5));
    let roles = RoleSelect::new().custom_id("s");
    assert!(roles.values().is_empty());
    check(roles, true, select(6));
    let mentionables = MentionableSelect::new().custom_id("s");
    assert!(mentionables.values().is_empty());
    check(mentionables, true, select(7));
    let channels = ChannelSelect::new().custom_id("s");
    assert!(channels.values().is_empty());
    check(channels, true, select(8));

    check(TextDisplay::new("hi").id(3), false, json!({"type": 10, "content": "hi", "id": 3}));
    let thumbnail =
        json!({"type": 11, "media": {"url": "https://x.y/a.png"}, "description": null, "spoiler": false});
    check(Thumbnail::new("https://x.y/a.png"), false, thumbnail.clone());
    let section = json!({"type": 9, "components": [{"type": 10, "content": "hi"}], "accessory": thumbnail});
    check(Section::new("hi", Thumbnail::new("https://x.y/a.png")), false, section);
    let file = json!({"type": 13, "file": {"url": "attachment://a"}, "spoiler": false});
    check(File::new("attachment://a"), false, file);
    check(Separator::new(), false, json!({"type": 14, "divider": true, "spacing": 1}));
    let container = json!({"type": 17, "accent_color": null, "spoiler": false,
                           "components": [{"type": 10, "content": "hi"}]});
    check(Container::new("hi"), false, container);

    // Only in modals.
    let input = json!({"type": 4, "style": 1, "label": "T", "custom_id": "t", "required": true});
    check(TextInput::new().label("T").custom_id("t"), false, input);
    let upload = json!({"type": 19, "custom_id": "f", "required": true});
    let files = FileUpload::new().custom_id("f");
    assert!(files.values().is_empty());
    check(files, false, upload.clone());
    let option = json!([{"label": "1", "value": "1", "default": false}]);
    let radio = RadioGroup::new().custom_id("r");
    radio.append_option(RadioGroupOption::new("1")).unwrap();
    check(radio, false, json!({"type": 21, "custom_id": "r", "required": true, "options": option}));
    let boxes = CheckboxGroup::new().custom_id("g");
    boxes.append_option(CheckboxGroupOption::new("1")).unwrap();
    assert!(boxes.values().is_empty());
    check(boxes, false, json!({"type": 22, "custom_id": "g", "required": true, "options": option}));
    check(Checkbox::new().custom_id("c"), false, json!({"type": 23, "custom_id": "c", "default": false}));

    let label = Label::new("L", FileUpload::new().custom_id("f"));
    let inner: Vec<_> = label.walk_children().iter().map(Item::type_).collect();
    assert_eq!(inner, [discord::ComponentType::FileUpload]);
    check(label, false, json!({"type": 18, "label": "L", "component": upload}));

    let roll = Roll(Button::new().label("R").custom_id("roll:6")).into_item();
    assert!(roll.is_dispatchable());
    assert_eq!(roll.to_component_dict()["custom_id"], "roll:6");
    assert_eq!(Roll::TEMPLATE, "roll:([0-9]+)");
}

#[test]
fn media_galleries_hold_ten_items() {
    let item = |n: u32| MediaGalleryItem::new(format!("https://x.y/{n}.png"));
    let gallery = MediaGallery::new([item(1)]);
    gallery.append_item(item(3)).unwrap();
    gallery.insert_item_at(1, item(2)).unwrap();
    let urls = |gallery: &MediaGallery| {
        let items = gallery.item().to_component_dict()["items"].take();
        let items = items.as_array().unwrap().clone();
        items.iter().map(|i| i["media"]["url"].as_str().unwrap()[12..13].to_owned()).collect::<String>()
    };
    assert_eq!(urls(&gallery), "123");
    gallery.remove_item(&gallery.items()[1]);
    assert_eq!(urls(&gallery), "13");
    for n in 0..8 {
        gallery.append_item(item(n)).unwrap();
    }
    let full = gallery.append_item(item(9)).unwrap_err();
    assert_eq!(full.to_string(), "maximum number of items has been exceeded");
    assert!(gallery.insert_item_at(0, item(9)).is_err());
    let same = MediaGallery::from_item(&gallery.item()).unwrap();
    same.clear_items();
    assert!(gallery.items().is_empty());
}

#[test]
fn containers_edit_and_search_their_children() {
    /// The same steps for a row, a section and a container.
    macro_rules! check {
        ($parent:expr, $child:expr) => {{
            let (parent, child) = ($parent, $child.id(7));
            parent.add_item(&child).unwrap();
            assert_eq!(parent.find_item(7), Some(child.item()));
            assert_eq!(parent.find_item(8), None);
            assert!(parent.walk_children().contains(&child.item()));
            assert_eq!(parent.to_component_dict()["components"].as_array().unwrap().len(), 2);
            parent.remove_item(&child);
            assert_eq!((parent.find_item(7), parent.children().len()), (None, 1));
            parent.clear_items();
            assert!(parent.children().is_empty());
        }};
    }
    check!(ActionRow::new(Button::new().label("a")), Button::new().label("b"));
    check!(Section::new("a", Button::new().label("x")), TextDisplay::new("b"));
    check!(Container::new("a"), TextDisplay::new("b"));

    let nested = Container::new(ActionRow::new(Button::new().label("deep").id(9)));
    assert_eq!(nested.find_item(9).unwrap().type_(), discord::ComponentType::Button);
}

#[tokio::test]
async fn views_edit_and_search_their_children() {
    let world = common::world(vec![data::guild()]).await;
    let view = View::new(());
    assert!(!view.is_dispatchable() && !view.has_components_v2());
    let button = Button::new().label("a").custom_id("a").id(5);
    view.add_item(&button).unwrap();
    assert!(view.is_dispatchable());
    assert_eq!(view.find_item(5), Some(button.item()));
    assert!(view.find_item(6).is_none());
    assert_eq!(view.walk_children(), [button.item()]);
    assert_eq!(view.to_components(), [json!({"type": 1, "components": [button.item().to_component_dict()]})]);

    let layout = LayoutView::new(());
    let text = TextDisplay::new("t").id(1);
    layout.add_item(&text).unwrap();
    assert!(layout.has_components_v2() && !layout.is_dispatchable());
    let row = ActionRow::new(Button::new().label("b").custom_id("b").id(2));
    layout.add_item(&row).unwrap();
    assert!(layout.is_dispatchable());
    assert_eq!((layout.walk_children().len(), layout.children().len()), (3, 2));
    assert_eq!(layout.find_item(2), row.children().pop());
    layout.remove_item(&text);
    assert_eq!(layout.to_components(), [row.to_component_dict()]);

    assert!(!layout.is_dispatching() && !layout.is_finished());
    world.channel().send("").view(&layout).await.unwrap();
    assert!(layout.is_dispatching());
    layout.stop();
    assert!(layout.is_finished() && !layout.is_dispatching());
    assert!(!tokio::time::timeout(SOON, layout.wait()).await.unwrap(), "stopped, not timed out");
    layout.clear_items();
    assert!(layout.children().is_empty());

    let modal = Modal::new(()).title("M");
    let label = Label::new("L", TextInput::new().custom_id("t").id(4)).id(3);
    modal.add_item(&label).unwrap();
    assert!(!modal.has_components_v2(), "labels do not count, as in discord.py");
    assert_eq!(modal.walk_children().len(), 2);
    assert_eq!(modal.find_item(4), Some(label.component()));
    modal.remove_item(&label);
    assert!(modal.find_item(3).is_none());
    modal.add_item(&label).unwrap();
    modal.clear_items();
    assert!(modal.children().is_empty() && !modal.is_dispatching() && !modal.is_finished());
    modal.stop();
    assert!(modal.is_finished() && !modal.wait().await);
}

/// Hooks written by hand, without the attribute macros.
#[derive(Default)]
struct Hooks {
    refused: AtomicU32,
    errors: AtomicU32,
    submitted: bool,
    timed_out: bool,
}

impl ViewState for Hooks {
    async fn interaction_check(&self, interaction: Interaction) -> discord::Result<bool> {
        let refuse = interaction.id == 1;
        self.refused.fetch_add(u32::from(refuse), Ordering::SeqCst);
        Ok(!refuse)
    }
    async fn on_error(
        &self,
        interaction: Interaction,
        error: discord::Error,
        _: Item,
    ) -> discord::Result<()> {
        self.errors.fetch_add(1, Ordering::SeqCst);
        interaction.response.send_message(error.to_string()).await?;
        Ok(())
    }
    async fn on_timeout(&mut self) -> discord::Result<()> {
        self.timed_out = true;
        Ok(())
    }
    async fn on_submit(&mut self, interaction: Interaction) -> discord::Result<()> {
        self.submitted = true;
        interaction.response.send_message("thanks").await?;
        Ok(())
    }
}

fn failing() -> Button {
    let button = Button::new().label("fail").custom_id("fail");
    button.callback(|_: Interaction| async { Err(discord::Error::msg("broken")) })
}

#[tokio::test]
async fn view_hooks_run() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(Hooks::default());
    view.add_item(failing()).unwrap();
    world.channel().send("x").view(&view).await.unwrap();
    world.press(1, "fail").await;
    world.press(2, "fail").await;
    assert_eq!(world.response(2).await["data"]["content"], "broken");
    {
        let state = view.state().await;
        assert_eq!((state.refused.load(Ordering::SeqCst), state.errors.load(Ordering::SeqCst)), (1, 1));
    }
    view.set_timeout(Some(Duration::from_millis(20)));
    timed_out(async || view.state().await.timed_out).await;

    let layout = LayoutView::new(Hooks::default());
    layout.add_item(ActionRow::new(failing())).unwrap();
    world.channel().send("").view(&layout).await.unwrap();
    world.press(3, "fail").await;
    assert_eq!(world.response(3).await["data"]["content"], "broken");
    layout.set_timeout(Some(Duration::from_millis(20)));
    timed_out(async || layout.state().await.timed_out).await;
    assert_eq!(layout.state().await.errors.load(Ordering::SeqCst), 1);
}

async fn timed_out(done: impl AsyncFn() -> bool) {
    let wait = async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(SOON, wait).await.expect("on_timeout did not run");
}

#[derive(ui::Items)]
struct Unsaved {
    #[item(Label::new("L", TextInput::new().custom_id("t")))]
    text: Label,
}

#[ui::modal(title = "M", custom_id = "m")]
impl Unsaved {
    async fn on_submit(&self, _interaction: Interaction) {
        assert_eq!(self.text.get_text(), "L");
        return Err(discord::Error::msg("not saved"));
    }
    async fn on_error(&self, interaction: Interaction, error: discord::Error) {
        interaction.response.send_message(error.to_string()).await?;
    }
}

async fn interaction_with<T: ViewState>(world: &mut common::World, modal: &Modal<T>, id: u64) {
    let press = data::button_press(id, &data::message(1, ""), "x");
    let interaction = world.event::<events::Interaction>("INTERACTION_CREATE", press).await;
    interaction.response.send_modal(modal.clone()).await.unwrap();
}

#[tokio::test]
async fn modal_hooks_run() {
    let mut world = common::world(vec![data::guild()]).await;
    let modal = Modal::new(Hooks::default()).title("M").custom_id("m");
    modal.add_item(Label::new("L", TextInput::new().custom_id("t"))).unwrap();
    interaction_with(&mut world, &modal, 10).await;
    assert!(modal.is_dispatching());

    let submit = |id: u64| {
        let field = json!({"type": 18, "component": {"type": 4, "custom_id": "t", "value": "v"}});
        data::interaction(id, 5, json!({"custom_id": "m", "components": [field]}))
    };
    world.event::<events::Interaction>("INTERACTION_CREATE", submit(1)).await;
    timed_out(async || modal.state().await.refused.load(Ordering::SeqCst) == 1).await;
    assert!(!modal.state().await.submitted, "the check refused it");
    world.gateway.event("INTERACTION_CREATE", submit(2)).await;
    assert_eq!(world.response(2).await["data"]["content"], "thanks");
    assert!(modal.state().await.submitted);
    let failing = Modal::new(Unsaved::default());
    interaction_with(&mut world, &failing, 12).await;
    world.gateway.event("INTERACTION_CREATE", submit(4)).await;
    assert_eq!(world.response(4).await["data"]["content"], "not saved");

    let modal = Modal::new(Hooks::default()).title("M");
    modal.add_item(Label::new("L", TextInput::new())).unwrap();
    modal.set_timeout(Some(Duration::from_millis(20)));
    interaction_with(&mut world, &modal, 11).await;
    timed_out(async || modal.state().await.timed_out).await;
}

#[tokio::test]
async fn an_item_can_check_interactions_itself() {
    let mut world = common::world(vec![data::guild()]).await;
    let asked = Arc::new(AtomicU32::new(0));
    let counter = asked.clone();
    let button =
        Button::new().label("x").custom_id("x").interaction_check(move |interaction: Interaction| {
            counter.fetch_add(1, Ordering::SeqCst);
            async move { Ok(interaction.id != 1) }
        });
    let button = button.callback(|interaction: Interaction| async move {
        interaction.response.send_message("in").await?;
        Ok(())
    });
    let view = View::new(());
    view.add_item(button).unwrap();
    world.channel().send("x").view(&view).await.unwrap();
    world.press(1, "x").await;
    world.press(2, "x").await;
    assert_eq!(world.response(2).await["data"]["content"], "in");
    assert!(world.mock.requests_to("POST", "/interactions/1/token-1/callback").is_empty());
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}
