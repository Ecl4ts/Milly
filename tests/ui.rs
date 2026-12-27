//! Selects, layouts, modals and dynamic items: the payloads they send, and what comes back.

mod common;

use std::time::Duration;

use common::World;
use discord::prelude::*;
use discord::ui::{
    ActionRow, ChannelSelect, Checkbox, CheckboxGroup, Container, DynamicItem, FileUpload, FromItem,
    IntoItem, Label, LayoutView, Match, MediaGallery, Mentionable, MentionableSelect, Modal, RadioGroup,
    RoleSelect, Section, Select, SelectedChannel, Separator, TextDisplay, TextInput, Thumbnail, UserSelect,
};
use discord::{
    ChannelType, CheckboxGroupOption, MediaGalleryItem, PartialEmoji, RadioGroupOption, SelectOption,
    SeparatorSpacing, TextStyle,
};
use discord_mock::data;
use serde_json::{Value, json};

/// Uses a component of the message that was sent last.
async fn use_component(
    world: &mut World,
    id: u64,
    kind: u8,
    custom_id: &str,
    values: Value,
    resolved: Value,
) {
    let sent = world.mock.requests_to("POST", "/channels/{id}/messages").pop().expect("no message").json();
    let mut data = json!({ "custom_id": custom_id, "component_type": kind, "values": values });
    data["resolved"] = resolved;
    let mut interaction = data::interaction(id, 3, data);
    interaction["message"] = data::sent_message(9000, &data::CHANNEL_ID.to_string(), &sent);
    world.gateway.event("INTERACTION_CREATE", interaction).await;
}

async fn content(world: &World, id: u64) -> Value {
    world.response(id).await["data"]["content"].clone()
}

// discord.py's tests/test_ui_buttons.py.

#[test]
fn button_init() {
    let button = Button::new().label("Click me!");
    assert_eq!(button.get_label().as_deref(), Some("Click me!"));
    assert_eq!(button.get_style(), ButtonStyle::Secondary);
    assert!(!button.is_disabled());
    assert!(button.get_url().is_none() && button.get_emoji().is_none() && button.get_sku_id().is_none());

    let button = Button::new().sku_id(1234567890);
    assert_eq!((button.get_style(), button.get_sku_id()), (ButtonStyle::Premium, Some(1234567890)));
    let button = Button::new().url("https://example.com");
    assert_eq!(button.get_style(), ButtonStyle::Link);
    assert_eq!(button.get_url().as_deref(), Some("https://example.com"));
    assert_eq!(button.get_custom_id(), None);
}

#[test]
fn button_emojis_and_setters() {
    for button in [Button::new().emoji("👍"), Button::new().emoji(PartialEmoji::new("👍"))] {
        assert_eq!(button.get_emoji().unwrap().name, "👍");
    }
    let button = Button::new();
    button.set_label("Click me!");
    button.set_style(ButtonStyle::Primary);
    button.set_disabled(true);
    button.set_emoji("👍");
    button.set_custom_id("test");
    assert_eq!(button.get_label().as_deref(), Some("Click me!"));
    assert_eq!(button.get_style(), ButtonStyle::Primary);
    assert!(button.is_disabled());
    assert_eq!(button.get_emoji().unwrap().name, "👍");
    assert_eq!(button.get_custom_id().as_deref(), Some("test"));
    button.set_label(None);
    assert_eq!(button.get_label(), None);
}

// discord.py's tests/test_ui_modals.py and tests/test_ui_selects.py.

#[tokio::test]
async fn modal_init_and_limits() {
    let modal = Modal::new(()).title("Temp Title");
    assert_eq!(modal.get_title().as_deref(), Some("Temp Title"));
    assert_eq!(modal.timeout(), None);
    let payload = modal.to_dict().unwrap();
    assert_eq!(payload["custom_id"], json!(modal.get_custom_id()));
    assert_eq!((&payload["title"], &payload["components"]), (&json!("Temp Title"), &json!([])));

    let item = TextInput::new().label("Test");
    modal.add_item(&item).unwrap();
    assert_eq!(modal.children(), [item.into_item()]);
    for _ in 1..5 {
        modal.add_item(TextInput::new().label("Test")).unwrap();
    }
    assert!(matches!(modal.add_item(TextInput::new().label("Test")), Err(discord::Error::ValueError(_))));
    modal.set_timeout(Some(Duration::from_secs(120)));
    assert_eq!(modal.timeout(), Some(Duration::from_secs(120)));

    let error = Modal::new(()).to_dict().unwrap_err();
    assert_eq!(error.to_string(), "Modal must have a title");
}

#[test]
fn select_takes_25_options() {
    let select = Select::new();
    for i in 1..=25 {
        select.add_option(i.to_string()).unwrap();
    }
    assert!(matches!(select.add_option("26"), Err(discord::Error::ValueError(_))));
}

// Payloads; the expected ones come from running discord.py.

#[tokio::test]
async fn layout_payload() {
    let world = common::world(vec![data::guild()]).await;
    let view = LayoutView::new(());
    view.add_item(TextDisplay::new("# Title")).unwrap();
    let section =
        Section::new(("one", TextDisplay::new("two")), Thumbnail::new("https://x.y/a.png").description("d"));
    let separator = Separator::new().spacing(SeparatorSpacing::Large).visible(false);
    let row = ActionRow::new(Button::new().label("Go").custom_id("go"));
    let container =
        Container::new((section, separator, row)).accent_colour(Colour::from(0x123456)).spoiler(true);
    view.add_item(&container).unwrap();
    view.add_item(MediaGallery::new([MediaGalleryItem::new("https://x.y/b.png").spoiler(true)])).unwrap();
    view.add_item(discord::ui::File::new("attachment://f.txt")).unwrap();
    assert_eq!(view.total_children_count(), 11);
    assert_eq!(view.content_length(), "# Titleonetwo".len());

    world.channel().send("").view(&view).await.unwrap();
    let sent = world.mock.expect("POST", "/channels/{id}/messages").await.json();
    assert_eq!(sent["flags"], json!(1 << 15));
    let expected = json!([
        {"type": 10, "content": "# Title"},
        {"type": 17, "accent_color": 1193046, "spoiler": true, "components": [
            {"type": 9, "components": [{"type": 10, "content": "one"}, {"type": 10, "content": "two"}],
             "accessory": {"type": 11, "spoiler": false, "media": {"url": "https://x.y/a.png"}, "description": "d"}},
            {"type": 14, "divider": false, "spacing": 2},
            {"type": 1, "components": [
                {"type": 2, "style": 2, "disabled": false, "label": "Go", "custom_id": "go"}]}]},
        {"type": 12, "items": [{"media": {"url": "https://x.y/b.png"}, "spoiler": true}]},
        {"type": 13, "file": {"url": "attachment://f.txt"}, "spoiler": false},
    ]);
    assert_eq!(sent["components"], expected);

    // A classic view cannot hold these.
    assert!(View::new(()).add_item(TextDisplay::new("x")).is_err());
}

#[tokio::test]
async fn select_payloads() {
    let world = common::world(vec![data::guild()]).await;
    let view = View::new(());
    let options = [
        SelectOption::new("a"),
        SelectOption::new("b").value("B").description("d").emoji("👍").default(true),
    ];
    view.add_item(Select::new().custom_id("s").placeholder("p").options(options).max_values(2)).unwrap();
    let channels = ChannelSelect::new().custom_id("c").channel_types([ChannelType::Text]);
    view.add_item(channels.default_values([Object::new(5)])).unwrap();
    view.add_item(UserSelect::new().custom_id("u").required(true)).unwrap();
    view.add_item(Button::new().label("x").row(4).custom_id("x")).unwrap();
    world.channel().send("").view(&view).await.unwrap();
    let sent = world.mock.expect("POST", "/channels/{id}/messages").await.json();
    let expected = json!([
        {"type": 1, "components": [{
            "type": 3, "custom_id": "s", "min_values": 1, "max_values": 2, "disabled": false, "required": true,
            "placeholder": "p", "options": [
                {"label": "a", "value": "a", "default": false},
                {"label": "b", "value": "B", "default": true, "description": "d", "emoji": {"id": null, "name": "👍"}}]}]},
        {"type": 1, "components": [{
            "type": 8, "custom_id": "c", "min_values": 1, "max_values": 1, "disabled": false, "required": false,
            "channel_types": [0], "default_values": [{"id": "5", "type": "channel"}]}]},
        {"type": 1, "components": [{
            "type": 5, "custom_id": "u", "min_values": 1, "max_values": 1, "disabled": false, "required": true}]},
        {"type": 1, "components": [
            {"type": 2, "style": 2, "disabled": false, "label": "x", "custom_id": "x"}]},
    ]);
    assert_eq!(sent["components"], expected);
}

#[tokio::test]
async fn modal_payload() {
    let modal = Modal::new(()).title("T").custom_id("m");
    modal.add_item(TextInput::new().label("N").custom_id("n")).unwrap();
    let radio = RadioGroup::new().custom_id("r");
    let radio = radio.options([RadioGroupOption::new("1"), RadioGroupOption::new("2").default(true)]);
    modal.add_item(Label::new("L", radio).description("D")).unwrap();
    modal.add_item(Label::new("F", FileUpload::new().custom_id("f").max_values(3).required(false))).unwrap();
    let boxes = CheckboxGroup::new().custom_id("g").options([CheckboxGroupOption::new("1")]);
    modal.add_item(Label::new("G", boxes)).unwrap();
    modal.add_item(Label::new("B", Checkbox::new().custom_id("b").default(true))).unwrap();
    let expected = json!({"custom_id": "m", "title": "T", "components": [
        {"type": 1, "components": [{"type": 4, "style": 1, "label": "N", "custom_id": "n", "required": true}]},
        {"type": 18, "label": "L", "description": "D", "component": {
            "type": 21, "custom_id": "r", "required": true, "options": [
                {"label": "1", "value": "1", "default": false}, {"label": "2", "value": "2", "default": true}]}},
        {"type": 18, "label": "F", "component": {
            "type": 19, "custom_id": "f", "max_values": 3, "required": false}},
        {"type": 18, "label": "G", "component": {
            "type": 22, "custom_id": "g", "required": true, "options": [
                {"label": "1", "value": "1", "default": false}]}},
        {"type": 18, "label": "B", "component": {"type": 23, "custom_id": "b", "default": true}}]});
    assert_eq!(modal.to_dict().unwrap(), expected);
}

// Interactions.

#[derive(Default)]
struct Picker {
    colours: Vec<String>,
}

#[ui::view]
impl Picker {
    #[ui::select(placeholder = "Colours", custom_id = "colours", max_values = 2, options = ["Red", "Green"])]
    async fn colour(&mut self, interaction: Interaction, select: Select) {
        self.colours = select.values();
        interaction.response.send_message(self.colours.join("+")).await?;
    }
    #[ui::select(cls = UserSelect, custom_id = "users")]
    async fn user(&mut self, interaction: Interaction, select: UserSelect) {
        let names: Vec<_> = select.values().iter().map(|user| user.display_name().to_string()).collect();
        interaction.response.send_message(names.join("+")).await?;
    }
    #[ui::select(cls = RoleSelect, custom_id = "roles")]
    async fn role(&mut self, interaction: Interaction, select: RoleSelect) {
        interaction.response.send_message(&select.values()[0].name).await?;
    }
    #[ui::select(cls = MentionableSelect, custom_id = "mentionables", max_values = 2)]
    async fn mentionable(&mut self, interaction: Interaction, select: MentionableSelect) {
        let values = select.values();
        let text = values.iter().map(|value| match value {
            Mentionable::User(user) => format!("user {}", user.name),
            Mentionable::Role(role) => format!("role {}", role.name),
        });
        interaction.response.send_message(text.collect::<Vec<_>>().join(", ")).await?;
    }
    #[ui::select(cls = ChannelSelect, custom_id = "channels", channel_types = [ChannelType::Text])]
    async fn channel(&mut self, interaction: Interaction, select: ChannelSelect) {
        let name = match &select.values()[0] {
            SelectedChannel::Channel(channel) => channel.name.to_string(),
            SelectedChannel::Thread(thread) => format!("thread {}", thread.name),
        };
        interaction.response.send_message(name).await?;
    }
}

#[tokio::test]
async fn every_select_gives_its_values() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(Picker::default());
    world.channel().send("Pick").view(&view).await.unwrap();
    use_component(&mut world, 1, 3, "colours", json!(["Red", "Green"]), Value::Null).await;
    assert_eq!(content(&world, 1).await, "Red+Green");
    assert_eq!(view.state().await.colours, ["Red", "Green"]);

    let bob = data::user(2001, "bob");
    let users = json!({ "users": { "2001": bob } });
    use_component(&mut world, 2, 5, "users", json!(["2001"]), users).await;
    assert_eq!(content(&world, 2).await, "bob");
    let role = data::role(5005, "Helpers", 1, 0);
    use_component(&mut world, 3, 6, "roles", json!(["5005"]), json!({ "roles": { "5005": role } })).await;
    assert_eq!(content(&world, 3).await, "Helpers");
    let both = json!({ "users": { "2001": bob }, "roles": { "5005": role } });
    use_component(&mut world, 4, 7, "mentionables", json!(["2001", "5005"]), both).await;
    assert_eq!(content(&world, 4).await, "user bob, role Helpers");
    let mut channel = data::channel(4000, "general", 0);
    channel["permissions"] = json!("0");
    let channels = json!({ "channels": { "4000": channel } });
    use_component(&mut world, 5, 8, "channels", json!(["4000"]), channels).await;
    assert_eq!(content(&world, 5).await, "general");
}

#[tokio::test]
async fn items_in_a_layout_can_be_used() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = LayoutView::new(());
    let button = Button::new().label("Go").custom_id("go").callback(|interaction: Interaction| async move {
        interaction.response.send_message("went").await?;
        Ok(())
    });
    view.add_item(Container::new(Section::new("Ready?", button))).unwrap();
    world.channel().send("").view(&view).await.unwrap();
    use_component(&mut world, 1, 2, "go", json!([]), Value::Null).await;
    assert_eq!(content(&world, 1).await, "went");
}

#[derive(ui::Items)]
struct Feedback {
    #[item(TextInput::new().label("Name").custom_id("name"))]
    name: TextInput,
    #[item(Label::new("More", TextInput::new().custom_id("more").style(TextStyle::Long).required(false)))]
    more: Label,
    #[item(Label::new("Size", RadioGroup::new().custom_id("size").options([RadioGroupOption::new("S")])))]
    size: Label,
}

#[ui::modal(title = "Feedback", custom_id = "feedback")]
impl Feedback {
    async fn on_submit(&self, interaction: Interaction) {
        if self.name.value() == "fail" {
            return Err(discord::Error::msg("no such name"));
        }
        let more = self.more.component().unwrap();
        let more = TextInput::from_item(&more).unwrap().value();
        let size = RadioGroup::from_item(&self.size.component().unwrap()).unwrap().value();
        interaction.response.send_message(format!("{} / {more} / {size:?}", self.name)).await?;
    }
    async fn on_error(&self, interaction: Interaction, error: discord::Error) {
        interaction.response.send_message(format!("Oops: {error}")).await?;
    }
}

struct Opener;

#[ui::view]
impl Opener {
    #[ui::button(label = "Open")]
    async fn open(&mut self, interaction: Interaction, _button: Button) {
        interaction.response.send_modal(Modal::new(Feedback::default())).await?;
    }
}

fn submit(id: u64, name: &str) -> Value {
    let components = json!([
        { "type": 1, "id": 1, "components": [{ "type": 4, "id": 2, "custom_id": "name", "value": name }] },
        { "type": 18, "id": 3, "component": { "type": 4, "id": 4, "custom_id": "more", "value": "text" } },
        { "type": 18, "id": 5, "component": { "type": 21, "id": 6, "custom_id": "size", "value": "S" } },
    ]);
    data::interaction(id, 5, json!({ "custom_id": "feedback", "components": components }))
}

#[tokio::test]
async fn a_modal_round_trip() {
    for (name, answer) in [("Ann", "Ann / text / Some(\"S\")"), ("fail", "Oops: no such name")] {
        let mut world = common::world(vec![data::guild()]).await;
        world.channel().send("Tell us").view(View::new(Opener)).await.unwrap();
        world.press(1, "Open").await;
        let opened = world.response(1).await;
        assert_eq!(opened["type"], 9);
        assert_eq!(
            (&opened["data"]["title"], &opened["data"]["custom_id"]),
            (&json!("Feedback"), &json!("feedback"))
        );
        assert_eq!(opened["data"]["components"].as_array().unwrap().len(), 3);
        world.gateway.event("INTERACTION_CREATE", submit(2, name)).await;
        assert_eq!(content(&world, 2).await, answer);
    }
}

struct Counter {
    item: Button,
    count: u32,
}

impl Counter {
    fn new(count: u32) -> Self {
        Self { item: Button::new().label(count.to_string()).custom_id(format!("count:{count}")), count }
    }
}

impl DynamicItem for Counter {
    type Item = Button;
    const TEMPLATE: &'static str = "count:(?P<count>[0-9]+)";

    fn item(&self) -> Button {
        self.item.clone()
    }
    async fn from_custom_id(_: Interaction, item: Button, match_: Match) -> discord::Result<Self> {
        assert_eq!((&match_["count"], match_.get("other")), (&match_[1], None));
        Ok(Self { item, count: match_["count"].parse()? })
    }
    async fn interaction_check(&mut self, _: Interaction) -> discord::Result<bool> {
        Ok(self.count < 10)
    }
    async fn callback(&mut self, interaction: Interaction) -> discord::Result<()> {
        self.item.set_label((self.count + 1).to_string());
        self.item.set_custom_id(format!("count:{}", self.count + 1));
        interaction.response.edit_message().view(self.item.view()).await?;
        Ok(())
    }
}

#[tokio::test]
async fn dynamic_items_are_rebuilt_from_their_custom_id() {
    let mut world = common::world(vec![data::guild()]).await;
    world.bot.add_dynamic_items::<Counter>();
    let view = View::new(());
    view.add_item(Counter::new(41)).unwrap();
    assert!(view.children()[0].is_persistent());
    drop(view);

    let press = |id: u64, count: u32| {
        let button = json!({ "type": 2, "style": 2, "label": "n", "custom_id": format!("count:{count}") });
        let sent = json!({ "content": "", "components": [{ "type": 1, "components": [button] }] });
        let message = data::sent_message(9000, &data::CHANNEL_ID.to_string(), &sent);
        data::button_press(id, &message, &format!("count:{count}"))
    };
    // The check refuses the first.
    world.gateway.event("INTERACTION_CREATE", press(1, 41)).await;
    world.gateway.event("INTERACTION_CREATE", press(2, 5)).await;
    let button = &world.response(2).await["data"]["components"][0]["components"][0];
    assert_eq!((&button["label"], &button["custom_id"]), (&json!("6"), &json!("count:6")));
    assert!(world.mock.requests_to("POST", "/interactions/1/token-1/callback").is_empty());

    world.bot.remove_dynamic_items::<Counter>();
    world.event::<events::Interaction>("INTERACTION_CREATE", press(3, 5)).await;
    world.bot.add_dynamic_items::<Counter>();
    world.gateway.event("INTERACTION_CREATE", press(4, 6)).await;
    world.response(4).await;
    assert!(world.mock.requests_to("POST", "/interactions/3/token-3/callback").is_empty());
}

#[tokio::test]
#[should_panic(expected = "must match the template")]
async fn a_dynamic_item_must_match_its_template() {
    let item = Counter { item: Button::new().custom_id("other"), count: 0 };
    let _ = View::new(()).add_item(item);
}

#[tokio::test]
async fn views_from_messages_and_refreshes() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(());
    let button = Button::new().label("Old").custom_id("b");
    view.add_item(&button).unwrap();
    view.add_item(Select::new().custom_id("s").options(["x"])).unwrap();
    let message = world.channel().send("Hi").view(&view).await.unwrap();

    let copy = View::from_message(&message).unwrap();
    let kinds: Vec<_> = copy.children().iter().map(|item| (item.custom_id(), item.row())).collect();
    assert_eq!(kinds, [(Some("b".into()), Some(0)), (Some("s".into()), Some(1))]);
    assert_eq!(LayoutView::from_message(&message).unwrap().children().len(), 2);
    assert!(View::<Picker>::downcast(&view).is_none());
    assert!(View::<()>::downcast(&button.view().unwrap()).is_some());

    // Somebody else edited the message, so the button of the running view follows.
    let row = json!([{ "type": 1, "components": [
        { "type": 2, "style": 4, "label": "New", "custom_id": "b", "disabled": true }] }]);
    let sent = json!({ "content": "Hi", "components": row });
    let update = data::sent_message(message.id, &data::CHANNEL_ID.to_string(), &sent);
    world.event::<events::RawMessageEdit>("MESSAGE_UPDATE", update).await;
    world.event::<events::Typing>("TYPING_START", json!({
        "channel_id": data::CHANNEL_ID.to_string(), "user_id": data::USER_ID.to_string(), "timestamp": 1,
        "guild_id": data::GUILD_ID.to_string(), "member": data::member(data::USER_ID, "alice", &[]),
    }))
    .await;
    assert_eq!((button.get_label().as_deref(), button.get_style()), (Some("New"), ButtonStyle::Danger));
    assert!(button.is_disabled());
}
