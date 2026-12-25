//! What a page's controls do: its filters, sort and search, the rows of its forms, its menus, and what is asked before a
//! button does its work. The page changes what it shows by itself; what only the app can do (ask the server, go
//! somewhere) comes back as [`Outcome`]s.

use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use witty_scene::{Direction, NodeId, Scene};
use witty_screens::{
    Action, Document, GuideGo, GuideMove, Node, Props, PropsExt, SectionItems, enabled, form_values, shown, value_of,
};

use crate::picker::{self, Card, Item, OUTSIDE, PICKER, SWATCHES, item_id};
use crate::{Page, Space, app_theme, objects, part_id, sections_of};

/// How long a slider stands still before what it was set to is sent.
const SETTLED: Duration = Duration::from_millis(500);
/// How many cards make a grid long.
const LONG_GRID: usize = 20;
/// At most this many pages of a grid are asked for on the way to a letter.
const JUMP_PAGES: u32 = 20;
/// The parts of a page the app adds to what the server drew: the clear button of a search box, the buttons of a hero.
pub(crate) const CLEAR: &str = "app/clear";
pub(crate) const SLIDE_BACK: &str = "app/slide-back";
pub(crate) const SLIDE_HOLD: &str = "app/slide-hold";
pub(crate) const SLIDE_ON: &str = "app/slide-on";
/// Before the number of the slide a dot shows.
pub(crate) const SLIDE_TO: &str = "app/slide-to/";

/// Something the app does for the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The page's address changes: these of its values, by name. An empty one is taken away.
    Query(Vec<(String, String)>),
    Run(Box<Deed>),
    /// Some of a section's items, at this address.
    Items(String),
    /// A section is to be shown another way (grid or list), which is kept for the person.
    View {
        section: String,
        view: String,
    },
    Focus(NodeId),
    Say(String),
    /// The page is asked for again.
    Again,
    /// A live section is asked for at this address, quietly: nothing is said, and an answer already on its way will do.
    /// What comes goes to [`Page::fill`]; when nothing does, what is shown stays and it is asked for again later.
    Reread(String),
    /// The whole page is asked for again, as quietly.
    RereadPage,
    /// The search page, for these words.
    Search(String),
    /// What was typed in a card of the app's own ([`Page::ask_words`]), and what it was for.
    Words {
        what: String,
        words: String,
    },
}

/// An action to carry out, and what of the page it is from.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Deed {
    pub action: Action,
    pub section: String,
    /// The control that was changed, which goes back to what it was when this fails: see [`Page::put_back`].
    pub control: Option<String>,
    /// The form that is saved by it: see [`Page::saved`].
    pub form: Option<String>,
}

/// What an open card is for.
#[derive(Clone, PartialEq)]
enum Purpose {
    /// How the grid is sorted: a filter bar's.
    Sort(String),
    /// All of a filter bar's fields.
    Filters(String),
    /// One of its fields, and whether the card of all of them opens again after it.
    Field {
        bar: String,
        field: String,
        back: bool,
    },
    Jump(String),
    /// Things to do, from a menu.
    Deeds(Vec<Deed>),
    Select(String),
    Slider(String),
    Colour {
        node: String,
        text: String,
    },
    /// A list of words, one to a line in the control's value: added to, taken from and put in order.
    Lines {
        node: String,
        lines: Vec<String>,
    },
    /// One of those words, while it is changed.
    Line {
        node: String,
        lines: Vec<String>,
        at: usize,
    },
    /// Words for something of the app's own, such as a name.
    Words {
        title: String,
        label: String,
        text: String,
        what: String,
    },
    /// A question before something is done, with the password, the code and the words it takes.
    Sure {
        deed: Box<Deed>,
        password: String,
        code: String,
        phrase: String,
        problem: String,
    },
}

pub(crate) struct Open {
    purpose: Purpose,
    /// It hasn't been drawn yet, so nothing of it has been scrolled.
    fresh: bool,
    /// Where focus goes when it closes.
    from: Option<NodeId>,
}

/// What waits until someone stops typing or moving.
enum Waiting {
    Search(String),
    Save(String),
}

/// What someone did to the page that the server doesn't know of yet.
#[derive(Default)]
pub(crate) struct Hand {
    open: Option<Open>,
    /// Unsaved changes: by form, then by what a control's change is kept under.
    changes: Vec<(String, String, Value)>,
    /// What controls outside forms were before their change was sent: by node.
    before: Vec<(String, Vec<(String, Value)>)>,
    /// What the open menu is called, and its entries.
    title: String,
    labels: Vec<String>,
    /// The words typed into a search box: by node.
    typed: Option<(String, String)>,
    /// A field that is being typed in, outside a form.
    typing: Option<String>,
    due: Option<(Instant, Waiting)>,
    /// On the way to a letter: the grid, the letter, and how many pages were asked for.
    jump: Option<(String, char, u32)>,
    /// The card of a grid to scroll to when the page is next drawn.
    pub(crate) seek: Option<String>,
    /// Where focus is.
    pub(crate) at: Option<NodeId>,
    /// The heroes that stand still because someone held them.
    pub(crate) held: Vec<String>,
    /// When the slides next change.
    pub(crate) slide: Option<Instant>,
}

pub(crate) fn find<'n>(node: &'n Node, id: &str) -> Option<&'n Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|child| find(child, id))
}

pub(crate) fn find_mut<'n>(node: &'n mut Node, id: &str) -> Option<&'n mut Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter_mut().find_map(|child| find_mut(child, id))
}

/// The node with this ID, the one it is in, and the form around it.
fn place<'n>(node: &'n Node, id: &str, form: Option<&'n Node>) -> Option<(&'n Node, &'n Node, Option<&'n Node>)> {
    let form = if node.component == "Form" { Some(node) } else { form };
    node.children.iter().find_map(|child| match child.id == id {
        true => Some((child, node, form)),
        false => place(child, id, form),
    })
}

fn first<'n>(node: &'n Node, component: &str) -> Option<&'n Node> {
    if node.component == component {
        return Some(node);
    }
    node.children.iter().find_map(|child| first(child, component))
}

pub(crate) fn control(node: &Node) -> Option<&Props> {
    node.props.object("control")
}

fn control_mut(node: &mut Node) -> Option<&mut Props> {
    node.props.get_mut("control").and_then(Value::as_object_mut)
}

/// Sections that are on the page only while a control says so come or go with it.
fn follow(document: &mut Document, id: &str) {
    fn followed(node: &Node, name: &str) -> bool {
        node.show_if.as_ref().is_some_and(|cond| cond.name == name) || node.children.iter().any(|c| followed(c, name))
    }
    let Some((_, parent, _)) = place(&document.root, id, None) else { return };
    let name = find(&document.root, id).and_then(control).map(|control| control.text("name")).unwrap_or_default();
    if !name.is_empty() && followed(&document.root, name) {
        let (name, value) = (name.to_owned(), value_of(&parent.children, name));
        document.set_value(&name, &value);
    }
}

/// A section with all that is in it, as the server answers it when it is asked for alone.
fn as_it_is(section: &Node) -> SectionItems {
    SectionItems {
        section: section.id.clone(),
        replace: true,
        items: section.children.clone(),
        props: section.props.clone(),
        action: section.action.clone(),
        live: section.live.clone(),
        state: section.state.clone(),
        next: section.props.object("more").map(|more| more.text("url").to_owned()).unwrap_or_default(),
        ..SectionItems::default()
    }
}

/// What a control's change is kept under: its name, or for one tick of several that share a name, which one it is.
fn key_of(control: &Props) -> String {
    match (control.text("type"), control.text("option")) {
        ("check", option) if !option.is_empty() => format!("{}\u{0}{option}", control.text("name")),
        _ => control.text("name").to_owned(),
    }
}

/// The value as a control sends it: a number field's as a number, or nothing when it is empty.
fn sent(control: &Props, value: &Value) -> Value {
    if control.text("type") != "field" || control.text("input") != "number" {
        return value.clone();
    }
    match value {
        Value::String(text) => match text.trim().replace(',', ".").parse::<f64>() {
            Ok(number) if number.is_finite() => as_number(number),
            _ => Value::Null,
        },
        other => other.clone(),
    }
}

fn as_number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 9e15 { Value::from(number as i64) } else { Value::from(number) }
}

fn words_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.as_f64().map_or_else(|| number.to_string(), picker::number),
        Some(Value::Array(list)) => list.iter().map(|value| words_of(Some(value))).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// A form's values with numbers as numbers.
fn values_of(form: &Node) -> Props {
    fn numbers(rows: &[Node], out: &mut Props) {
        for row in rows {
            if let Some(control) = control(row)
                && let Some(value) = out.get_mut(control.text("name"))
                && control.text("input") == "number"
            {
                *value = sent(control, value);
            }
            numbers(&row.children, out);
        }
    }
    let mut out = form_values(form);
    numbers(&form.children, &mut out);
    out
}

/// What is wrong with a control's value, in words. The server checks the same again when it is saved.
fn problem_of(control: &Props, rows: &[Node]) -> Option<String> {
    let value = control.get("value");
    let (kind, required) = (control.text("type"), control.flag("required", false));
    if matches!(kind, "switch" | "check") {
        let off = required && control.text("option").is_empty() && value != Some(&Value::Bool(true));
        return off.then(|| "This has to be on.".to_owned());
    }
    let text = words_of(value);
    let twin = control.text("matches");
    if !twin.is_empty() && text != words_of(Some(&value_of(rows, twin))) {
        return Some("These don't match.".to_owned());
    }
    if kind == "radio" {
        let none = required && value_of(rows, control.text("name")).is_null();
        return none.then(|| "Choose one.".to_owned());
    }
    if text.is_empty() {
        let missing = required && !(kind == "secret" && control.flag("hasValue", false));
        return missing.then(|| "This can't be empty.".to_owned());
    }
    if kind == "field" && control.text("input") == "number" {
        let Some(number) = sent(control, &Value::String(text)).as_f64() else {
            return Some("This has to be a number.".to_owned());
        };
        return match (control.num("min"), control.num("max")) {
            (Some(min), _) if number < min => Some(format!("This can't be less than {}.", picker::number(min))),
            (_, Some(max)) if number > max => Some(format!("This can't be more than {}.", picker::number(max))),
            _ => None,
        };
    }
    if !matches!(kind, "field" | "secret" | "path") {
        return None;
    }
    let least = control.int("minLength", 0);
    if (text.chars().count() as i64) < least {
        return Some(format!("This needs at least {least} characters."));
    }
    let pattern = control.text("pattern");
    // One that can't be read here is left for the server to check.
    let wrong = !pattern.is_empty()
        && regex::Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|pattern| !pattern.is_match(&text));
    wrong.then(|| control.text_or("patternHint", "This isn't written the right way.").to_owned())
}

/// Every control of a form that is wrong: its node, and why, in the page's order.
fn problems(rows: &[Node], out: &mut Vec<(String, String)>) {
    for row in rows.iter().filter(|row| shown(row, rows)) {
        if let Some(why) = control(row).filter(|_| enabled(row, rows)).and_then(|control| problem_of(control, rows)) {
            out.push((row.id.clone(), why));
        }
        problems(&row.children, out);
    }
}

/// Runs `with` on every node that has a control.
fn each_control(node: &mut Node, with: &mut dyn FnMut(&mut Props)) {
    if let Some(control) = control_mut(node) {
        with(control);
    }
    for child in &mut node.children {
        each_control(child, with);
    }
}

/// Puts a change into the control it is kept under.
fn lay(control: &mut Props, key: &str, value: &Value) {
    if key.is_empty() || key_of(control) != key {
        return;
    }
    let now = match control.text("type") {
        "radio" => Value::Bool(value.as_str() == Some(control.text("option"))),
        _ => value.clone(),
    };
    control.insert("value".into(), now);
}

fn letter_of(title: &str) -> char {
    let title = title.trim();
    let lower = title.to_lowercase();
    let bare =
        ["the ", "a ", "an "].iter().find(|word| lower.starts_with(**word)).map_or(title, |word| &title[word.len()..]);
    bare.trim_start().chars().next().map(|c| c.to_ascii_uppercase()).filter(char::is_ascii_uppercase).unwrap_or('#')
}

/// Whether an action has something to be asked before it is carried out.
fn asks(action: &Action) -> bool {
    !action.reauth.is_empty() || !action.phrase.is_empty() || !action.confirm.is_empty()
}

impl Page {
    /// The page as it is with what someone did to it since it was last drawn.
    pub(crate) fn now(&self) -> &Document {
        self.edited.as_deref().unwrap_or_else(|| self.document())
    }

    pub(crate) fn edit(&mut self, change: impl FnOnce(&mut Document)) {
        let mut document = self.edited.take().unwrap_or_else(|| Box::new(self.document().clone()));
        change(&mut document);
        self.edited = Some(document);
    }

    /// Lays what isn't saved yet over a newer version of the page.
    pub(crate) fn lay_changes(&self, document: &mut Document) {
        for (form, key, value) in &self.hand.changes {
            if let Some(form) = find_mut(&mut document.root, form) {
                each_control(form, &mut |control| lay(control, key, value));
            }
        }
        if let Some((node, words)) = &self.hand.typed
            && let Some(node) = find_mut(&mut document.root, node)
        {
            node.props.insert("query".into(), words.as_str().into());
        }
        if let Some(typing) = &self.hand.typing
            && let Some(typed) = find(&self.now().root, typing).and_then(control).and_then(|c| c.get("value")).cloned()
            && let Some(control) = find_mut(&mut document.root, typing).and_then(control_mut)
        {
            control.insert("value".into(), typed);
        }
    }

    fn section(&self, node: &str) -> String {
        sections_of(self.now()).remove(node).unwrap_or_default()
    }

    /// What the server says a stop does, as it says it.
    fn action_at(&self, node: &str, part: &str) -> Option<Action> {
        let laid = self.sheet.borrow_dependent();
        let dock = laid.dock.iter().flat_map(|dock| &dock.scene.stops);
        let stop = laid.scene.stops.iter().chain(dock).find(|stop| stop.node == node && stop.part == part)?;
        stop.action.as_deref().cloned()
    }

    fn stop_at(&self, id: NodeId) -> Option<(String, String)> {
        let laid = &self.sheet.borrow_dependent().scene;
        let stop = laid.stops.iter().find(|stop| part_id("", stop.node, stop.part) == id)?;
        Some((stop.node.to_owned(), stop.part.to_owned()))
    }

    /// Something is open over the page, which Back closes.
    pub fn is_asking(&self) -> bool {
        self.hand.open.is_some()
    }

    /// Whether anything on the page was changed and not saved.
    pub fn is_changed(&self) -> bool {
        !self.hand.changes.is_empty()
    }

    fn open(&mut self, purpose: Purpose) -> Vec<Outcome> {
        // One card after another goes back to where the first was opened from.
        let from = match self.hand.open.take() {
            Some(open) => open.from,
            None => self.hand.at,
        };
        self.hand.open = Some(Open { purpose, fresh: true, from });
        let first = self.card().map(|card| card.first());
        first.map(Outcome::Focus).into_iter().collect()
    }

    /// Closes what is open over the page. Focus goes back to where it was.
    pub fn close(&mut self) -> Vec<Outcome> {
        let Some(open) = self.hand.open.take() else { return Vec::new() };
        // Leaving one word goes back to its list; an empty one isn't kept.
        if let Purpose::Line { node, lines, .. } = &open.purpose {
            let node = node.clone();
            let lines = lines.iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
            self.hand.open = Some(Open { purpose: Purpose::Lines { node, lines }, fresh: true, from: open.from });
            return self.card().map(|card| Outcome::Focus(card.first())).into_iter().collect();
        }
        if let Purpose::Slider(node) = &open.purpose
            && matches!(&self.hand.due, Some((_, Waiting::Save(at))) if at == node)
        {
            let node = node.clone();
            self.hand.due = None;
            let mut out: Vec<_> = open.from.map(Outcome::Focus).into_iter().collect();
            out.extend(self.save(&node));
            return out;
        }
        open.from.map(Outcome::Focus).into_iter().collect()
    }

    fn bar(&self, id: &str) -> Option<&Node> {
        find(&self.now().root, id)
    }

    /// What the open card looks like now.
    fn card(&self) -> Option<Card> {
        let open = self.hand.open.as_ref()?;
        let options = |from: &Props| {
            let value = from.id("value");
            objects(from, "options")
                .map(|option| {
                    let label = match (option.text("label"), option.text("hint")) {
                        (label, "") => label.to_owned(),
                        (label, hint) => format!("{label}\n{hint}"),
                    };
                    Item::choice(label, option.id("value") == value)
                })
                .collect::<Vec<_>>()
        };
        let named = |node: &str| {
            let node = self.bar(node)?;
            Some((node.props.text("title").to_owned(), control(node)?))
        };
        Some(match &open.purpose {
            Purpose::Sort(bar) => {
                let sort = self.bar(bar)?.props.object("sort")?;
                let mut items = options(sort);
                if sort.text("value") != "shuffle" {
                    let down = sort.flag("desc", false);
                    items.push(Item::button(if down { "Turn around: descending" } else { "Turn around: ascending" }));
                }
                Card::new("Sort", items)
            }
            Purpose::Filters(bar) => {
                let bar = self.bar(bar)?;
                let mut items: Vec<_> = objects(&bar.props, "fields")
                    .map(|field| {
                        Item::deed(format!("{}: {}", field.text("label"), crate::chosen(field).unwrap_or("Any")))
                    })
                    .collect();
                if items.is_empty() {
                    items = vec![Item::Words("Nothing to filter by.".into()), Item::button("Close")];
                } else {
                    items.push(Item::button("Clear"));
                }
                Card::new("Filter", items)
            }
            Purpose::Field { bar, field, .. } => {
                let field = objects(&self.bar(bar)?.props, "fields").find(|each| each.text("id") == field)?;
                let mut items = vec![Item::choice("Any", field.id("value").is_empty())];
                items.extend(options(field));
                Card::new(field.text("label"), items)
            }
            Purpose::Jump(_) => {
                Card::new("Jump to a letter", letters().map(|letter| Item::deed(letter.to_string())).collect())
            }
            Purpose::Deeds(deeds) => {
                let labels = self.hand.labels.iter().take(deeds.len());
                Card::new(self.hand.title.clone(), labels.map(Item::deed).collect())
            }
            Purpose::Select(node) => {
                let (title, control) = named(node)?;
                Card::new(title, options(control))
            }
            Purpose::Slider(node) => {
                let (title, control) = named(node)?;
                let (min, max, step) = ends(control);
                let gauge = Item::Gauge {
                    label: title.clone(),
                    min,
                    max,
                    step,
                    now: control.num("value").unwrap_or(min),
                    unit: control.text("unit").to_owned(),
                };
                Card::new(title, vec![gauge, Item::main("Done")])
            }
            Purpose::Colour { node, text } => {
                let (title, control) = named(node)?;
                let value = control.text("value");
                let mut items = Vec::new();
                if control.flag("allowEmpty", false) {
                    items.push(Item::choice("None", value.is_empty()));
                }
                items.extend(SWATCHES.iter().map(|(name, hex)| Item::Choice {
                    label: (*name).to_owned(),
                    on: Some(value.eq_ignore_ascii_case(hex)),
                    swatch: Some((*hex).to_owned()),
                }));
                items.push(Item::Field { label: "Another, as #rrggbb".into(), value: text.clone(), secret: false });
                items.push(Item::main("Use this color"));
                Card::new(title, items)
            }
            Purpose::Lines { node, lines } => {
                let (title, _) = named(node)?;
                let mut items: Vec<Item> = if lines.is_empty() {
                    vec![Item::Words("Nothing is listed yet.".into())]
                } else {
                    lines.iter().map(Item::deed).collect()
                };
                items.extend([Item::button("Add one"), Item::main("Done"), Item::button("Cancel")]);
                Card::new(title, items)
            }
            Purpose::Line { node, lines, at } => {
                let (title, _) = named(node)?;
                let value = lines.get(*at)?.clone();
                let mut items = vec![Item::Field { label: title.clone(), value, secret: false }];
                if *at > 0 {
                    items.push(Item::button("Move up"));
                }
                if at + 1 < lines.len() {
                    items.push(Item::button("Move down"));
                }
                items.extend([Item::button("Remove"), Item::main("Done")]);
                Card::new(title, items)
            }
            Purpose::Words { title, label, text, .. } => {
                let field = Item::Field { label: label.clone(), value: text.clone(), secret: false };
                Card::new(title.clone(), vec![field, Item::main("Done"), Item::button("Cancel")])
            }
            Purpose::Sure { deed, password, code, phrase, problem } => {
                let action = &deed.action;
                let mut items = Vec::new();
                if !action.confirm.is_empty() {
                    items.push(Item::Words(action.confirm.clone()));
                }
                if !action.phrase.is_empty() {
                    items.push(Item::Words(format!("Type “{}” to go on.", action.phrase)));
                    items.push(Item::Field { label: "Type it here".into(), value: phrase.clone(), secret: false });
                }
                if !action.reauth.is_empty() {
                    items.push(Item::Field { label: "Your password".into(), value: password.clone(), secret: true });
                }
                if action.reauth == "passwordAndCode" {
                    let label = "The code from your authenticator, if you use one".into();
                    items.push(Item::Field { label, value: code.clone(), secret: false });
                }
                if !problem.is_empty() {
                    items.push(Item::Wrong(problem.clone()));
                }
                items.push(Item::main("Continue"));
                items.push(Item::button("Cancel"));
                Card::new("Are you sure?", items)
            }
        })
    }

    /// Draws what is open over the page, over everything else in the scene.
    pub fn overlay(
        &mut self,
        scene: &mut Scene,
        before: Option<&Scene>,
        space: &Space,
        text: &mut dyn witty_scene::TextMeasure,
    ) {
        let Some(card) = self.card() else {
            // What it was about has gone from the page.
            self.hand.open = None;
            return;
        };
        let Some(open) = &mut self.hand.open else { return };
        let before = before.filter(|_| !std::mem::take(&mut open.fresh));
        picker::draw(&card, scene, before, (space, &app_theme(&self.theme)), text);
    }

    /// Where focus goes inside what is open, which it can't leave.
    pub(crate) fn next_in_card(&self, from: NodeId, direction: Direction) -> Option<NodeId> {
        let card = self.card()?;
        let stops: Vec<usize> = (0..card.items.len()).filter(|at| card.items[*at].stops()).collect();
        let Some(at) = stops.iter().position(|at| item_id(*at) == from) else { return Some(card.first()) };
        let to = match direction {
            Direction::Down | Direction::Next => stops.get(at + 1),
            Direction::Up | Direction::Previous => at.checked_sub(1).and_then(|at| stops.get(at)),
            _ => None,
        };
        Some(to.copied().map_or(from, item_id))
    }

    /// Whether left and right change what has focus: a slider.
    pub fn keeps(&self, from: NodeId, direction: Direction) -> bool {
        if !matches!(direction, Direction::Left | Direction::Right) {
            return false;
        }
        if self.is_asking() {
            return self.gauge_at(from).is_some();
        }
        self.slider_at(from).is_some()
    }

    fn gauge_at(&self, id: NodeId) -> Option<String> {
        match &self.hand.open.as_ref()?.purpose {
            Purpose::Slider(node) if id == item_id(0) => Some(node.clone()),
            _ => None,
        }
    }

    fn slider_at(&self, id: NodeId) -> Option<String> {
        let (node, _) = self.stop_at(id)?;
        let found = find(&self.now().root, &node)?;
        (control(found)?.text("type") == "slider").then_some(node)
    }

    /// Left (`false`) or right was pressed on a slider. `None` when there is none there.
    pub fn step(&mut self, on: bool) -> Option<Vec<Outcome>> {
        let at = self.hand.at?;
        let way = if on { Direction::Right } else { Direction::Left };
        if let Some(hero) = self.hero_edge(at, way) {
            return Some(self.turn_slide(&hero, on != self.space.right_to_left));
        }
        let node = if self.is_asking() { self.gauge_at(at)? } else { self.slider_at(at)? };
        let on = on != self.space.right_to_left;
        self.slide_by(&node, if on { 1.0 } else { -1.0 })
    }

    fn slide_by(&mut self, node: &str, steps: f64) -> Option<Vec<Outcome>> {
        let found = control(find(&self.now().root, node)?)?;
        let (min, _, step) = ends(found);
        let to = found.num("value").unwrap_or(min) + steps * step;
        self.slide_to(node, to)
    }

    fn slide_to(&mut self, node: &str, to: f64) -> Option<Vec<Outcome>> {
        let (row, parent, _) = place(&self.now().root, node, None)?;
        if !enabled(row, &parent.children) {
            return Some(Vec::new());
        }
        let found = control(row)?;
        let (min, max, step) = ends(found);
        let to = (min + ((to - min) / step).round() * step).clamp(min, max);
        let told = picker::with_unit((to * 1000.0).round() / 1000.0, found.text("unit"));
        self.change(node, as_number((to * 1000.0).round() / 1000.0));
        self.hand.due = Some((Instant::now() + SETTLED, Waiting::Save(node.to_owned())));
        Some(vec![Outcome::Say(told)])
    }

    /// A screen reader set a slider. `None` when there is none there.
    pub fn set_value(&mut self, id: NodeId, to: f64) -> Option<Vec<Outcome>> {
        let node = if self.is_asking() { self.gauge_at(id)? } else { self.slider_at(id)? };
        self.slide_to(&node, to)
    }

    /// Changes a control on the page. In a form the change is kept until it is saved.
    fn change(&mut self, id: &str, value: Value) {
        let root = &self.now().root;
        let Some((row, parent, form)) = place(root, id, None) else { return };
        let Some(changed) = control(row) else { return };
        let (key, kind, option) = (key_of(changed), changed.text("type").to_owned(), changed.text("option").to_owned());
        let form = form.map(|form| form.id.clone());
        let parent = parent.id.clone();
        // What a radio's group is set to is the option that was chosen.
        let kept = if kind == "radio" { Value::String(option) } else { value };
        if form.is_none() && !self.hand.before.iter().any(|(node, _)| node == id) {
            let group =
                |row: &Node| control(row).is_some_and(|c| row.id == id || (kind == "radio" && key_of(c) == key));
            let was = place(root, id, None).map_or(&[][..], |(_, parent, _)| &parent.children);
            let was = was
                .iter()
                .filter(|row| group(row))
                .map(|row| (row.id.clone(), control(row).and_then(|c| c.get("value")).cloned().unwrap_or(Value::Null)))
                .collect();
            self.hand.before.push((id.to_owned(), was));
        }
        if let Some(form) = &form
            && !key.is_empty()
        {
            self.hand.changes.retain(|(at, each, _)| at != form || *each != key);
            self.hand.changes.push((form.clone(), key.clone(), kept.clone()));
        }
        let scope = form.unwrap_or(parent);
        self.edit(|document| {
            if kind == "radio" && !key.is_empty() {
                if let Some(scope) = find_mut(&mut document.root, &scope) {
                    each_control(scope, &mut |control| lay(control, &key, &kept));
                }
            } else if let Some(control) = find_mut(&mut document.root, id).and_then(control_mut) {
                control.insert("value".into(), kept);
            }
            if let Some(control) = find_mut(&mut document.root, id).and_then(control_mut) {
                control.remove("error");
            }
            follow(document, id);
        });
    }

    /// Sends what a control was set to: by its own command, or its row's. In a form it waits for the form.
    fn save(&mut self, id: &str) -> Vec<Outcome> {
        let Some((row, parent, form)) = place(&self.now().root, id, None) else { return Vec::new() };
        let Some(changed) = control(row) else { return Vec::new() };
        let own =
            changed.object("save").and_then(|save| serde_json::from_value::<Action>(Value::Object(save.clone())).ok());
        let (kind, name) = (changed.text("type"), changed.text("name"));
        let value = match kind {
            "radio" => changed.text("option").into(),
            "check" if !changed.text("option").is_empty() => value_of(&parent.children, name),
            _ => sent(changed, changed.get("value").unwrap_or(&Value::Null)),
        };
        let action = if let Some(mut save) = own {
            save.params.insert("values".into(), Value::Object(Map::from_iter([(name.to_owned(), value.clone())])));
            save.params.insert("name".into(), name.into());
            save.params.insert("value".into(), value);
            save
        } else if form.is_some() {
            return Vec::new();
        } else if let Some(action) = row.action.as_deref() {
            let mut action = action.clone();
            // A switch's, a tick's or a radio's action says already what it is for.
            if !matches!(kind, "switch" | "check" | "radio") {
                action.params.insert("value".into(), value);
            }
            action
        } else {
            return Vec::new();
        };
        if let Some(why) = problem_of(changed, &parent.children) {
            self.wrong(&[(id.to_owned(), why.clone())]);
            return vec![Outcome::Say(why)];
        }
        let deed = Deed { action, section: self.section(id), control: Some(id.to_owned()), form: None };
        self.run(deed)
    }

    /// Says beside each control what is wrong with it.
    fn wrong(&mut self, problems: &[(String, String)]) {
        self.edit(|document| {
            for (node, why) in problems {
                if let Some(control) = find_mut(&mut document.root, node).and_then(control_mut) {
                    control.insert("error".into(), why.as_str().into());
                }
            }
        });
    }

    /// What the server says is wrong, by the names of the controls. Answers the ones the page doesn't have.
    pub fn errors(&mut self, errors: &[(String, String)]) -> (Vec<Outcome>, Vec<(String, String)>) {
        let mut found = Vec::new();
        let mut rest = Vec::new();
        for (name, why) in errors {
            fn named<'n>(node: &'n Node, name: &str) -> Option<&'n Node> {
                if control(node).is_some_and(|control| control.text("name") == name || key_of(control) == *name) {
                    return Some(node);
                }
                node.children.iter().find_map(|child| named(child, name))
            }
            match named(&self.now().root, name) {
                Some(node) => found.push((node.id.clone(), why.clone())),
                None => rest.push((name.clone(), why.clone())),
            }
        }
        self.wrong(&found);
        (Self::go_to_first(&found), rest)
    }

    fn go_to_first(problems: &[(String, String)]) -> Vec<Outcome> {
        let Some((node, why)) = problems.first() else { return Vec::new() };
        vec![Outcome::Focus(part_id("", node, "")), Outcome::Say(why.clone())]
    }

    /// The change that was sent wasn't taken: the control is what it was.
    pub fn put_back(&mut self, node: &str) {
        let Some(at) = self.hand.before.iter().position(|(each, _)| each == node) else { return };
        let (_, was) = self.hand.before.remove(at);
        self.edit(|document| {
            for (row, value) in was {
                if let Some(control) = find_mut(&mut document.root, &row).and_then(control_mut) {
                    control.insert("value".into(), value);
                }
            }
        });
    }

    /// The change that was sent was taken.
    pub fn kept(&mut self, node: &str) {
        self.hand.before.retain(|(each, _)| each != node);
    }

    /// A form was saved: what was changed in it is the server's now.
    pub fn saved(&mut self, form: &str) {
        self.hand.changes.retain(|(each, ..)| each != form);
    }

    /// Values for the page's controls, by name, as a picker over it answers.
    pub fn set(&mut self, values: &Map<String, Value>) {
        fn named(node: &Node, name: &str, out: &mut Vec<String>) {
            if control(node).is_some_and(|control| control.text("name") == name) {
                out.push(node.id.clone());
            }
            node.children.iter().for_each(|child| named(child, name, out));
        }
        for (name, value) in values {
            let mut rows = Vec::new();
            named(&self.now().root, name, &mut rows);
            for row in rows {
                self.change(&row, value.clone());
                self.hand.before.retain(|(each, _)| *each != row);
            }
        }
    }

    /// Nodes that take the place of those with the same IDs.
    pub fn swap(&mut self, nodes: Vec<Node>) {
        self.edit(|document| {
            for node in nodes {
                if let Some(at) = find_mut(&mut document.root, &node.id) {
                    *at = node;
                }
            }
            renumber(document);
        });
    }

    /// Only these sections, as a newer version of the page has them. What else is on the page stays as it is.
    pub fn renew(&mut self, fresh: &Document, sections: &[String]) {
        let fresh = fresh.clone();
        let age = self.age(Instant::now()) as i64;
        self.edit(|document| {
            let before = document.clone();
            for id in sections {
                match (find(&fresh.root, id), find_mut(&mut document.root, id)) {
                    (Some(now), Some(at)) => {
                        *at = now.clone();
                        // What counts down in it does so from now, not from when the page came.
                        document.apply(as_it_is(now), age);
                    }
                    (None, Some(_)) => drop_node(&mut document.root, id),
                    _ => {}
                }
            }
            document.keep(&before);
            renumber(document);
        });
        let mut document = self.edited.take().unwrap_or_else(|| Box::new(self.document().clone()));
        self.lay_changes(&mut document);
        self.edited = Some(document);
    }

    /// Carries an action out, after what it has to have asked.
    fn run(&mut self, deed: Deed) -> Vec<Outcome> {
        if asks(&deed.action) {
            let (password, code, phrase, problem) = Default::default();
            return self.open(Purpose::Sure { deed: Box::new(deed), password, code, phrase, problem });
        }
        vec![Outcome::Run(Box::new(deed))]
    }

    /// Asks what an action that came from elsewhere has to have asked, or answers to run it.
    pub fn ask(&mut self, deed: Deed) -> Vec<Outcome> {
        self.run(deed)
    }

    /// Someone pressed a control of the page: the node and the part of it that the scene's action names.
    pub fn press(&mut self, node: &str, part: &str) -> Vec<Outcome> {
        if node == PICKER {
            return self.press_card(part);
        }
        let action = self.action_at(node, part);
        let Some((found, parent, form)) = place(&self.now().root, node, None) else { return Vec::new() };
        let found = found.clone();
        let p = &found.props;
        match (found.component.as_str(), part) {
            ("ListItem", "") if control(&found).is_some() => {
                if !enabled(&found, &parent.children) {
                    let why = control(&found).map_or("", |control| control.text("why"));
                    return vec![Outcome::Say(
                        if why.is_empty() { "This can't be changed now." } else { why }.to_owned(),
                    )];
                }
                // A form with nothing to run is only shown.
                if form.is_some_and(|form| form.action.is_none())
                    && control(&found).is_some_and(|control| !control.contains_key("save"))
                {
                    return Vec::new();
                }
                self.press_control(&found)
            }
            ("FilterBar", "sort") => self.open(Purpose::Sort(found.id)),
            ("FilterBar", field) if !field.is_empty() => {
                self.open(Purpose::Field { bar: found.id.clone(), field: field.to_owned(), back: false })
            }
            ("SeasonList", url) if objects(p, "seasons").any(|season| season.text("url") == url && !url.is_empty()) => {
                let url = url.to_owned();
                self.edit(|document| {
                    let Some(list) = find_mut(&mut document.root, &found.id) else { return };
                    let seasons = list.props.get_mut("seasons").and_then(Value::as_array_mut);
                    for season in seasons.into_iter().flatten().filter_map(Value::as_object_mut) {
                        let on = season.text("url") == url;
                        season.insert("selected".into(), on.into());
                    }
                });
                vec![Outcome::Items(url)]
            }
            ("SearchBox", CLEAR) => {
                self.search(&found.id, String::new());
                let mut out = vec![Outcome::Focus(part_id("", &found.id, "")), Outcome::Say("Cleared".into())];
                out.extend(self.search_now(&found.id));
                out
            }
            ("SearchBox", _) => self.search_now(&found.id),
            // The find box of a long cast and crew: what it holds only picks among the people on the page.
            ("Credits", "find.clear") => {
                self.search(&found.id, String::new());
                vec![Outcome::Focus(part_id("find", &found.id, "")), Outcome::Say("Cleared".into())]
            }
            ("Form", "submit") => self.submit(&found),
            (_, SLIDE_BACK | SLIDE_ON) => self.turn_slide(&found.id, part == SLIDE_ON),
            (_, dot) if dot.starts_with(SLIDE_TO) => {
                let to = dot[SLIDE_TO.len()..].parse().unwrap_or(0);
                self.show_slide(&found.id, to)
            }
            (_, SLIDE_HOLD) => {
                let held = &mut self.hand.held;
                let on = held.contains(&found.id);
                if on {
                    held.retain(|each| *each != found.id)
                } else {
                    held.push(found.id.clone())
                }
                self.hand.slide = None;
                vec![Outcome::Say(if on { "The slides change by themselves" } else { "The slides stand still" }.into())]
            }
            (_, "more") if action.is_none() => {
                if let Some(url) = p.object("more").map(|more| more.text("url")).filter(|url| !url.is_empty()) {
                    return vec![Outcome::Items(url.to_owned())];
                }
                self.more(&found)
            }
            _ => match action {
                Some(action) => self.does(action, &found),
                None => Vec::new(),
            },
        }
    }

    /// The buttons there was no room for, as a menu.
    fn more(&mut self, node: &Node) -> Vec<Outcome> {
        let slide = self.view.slides.get(&node.id).copied().unwrap_or(0);
        let props = match node.component.as_str() {
            "Hero" => node.children.get(slide % node.children.len().max(1)).map(|slide| &slide.props),
            _ => Some(&node.props),
        };
        let Some(props) = props else { return Vec::new() };
        let section = self.section(&node.id);
        let entries: Vec<(String, Deed)> = objects(props, "actions")
            .skip(props.int("menuAfter", 0).max(0) as usize)
            .filter_map(|button| {
                let action = button.get("action").cloned().and_then(|action| serde_json::from_value(action).ok())?;
                let deed = Deed { action, section: section.clone(), ..Deed::default() };
                Some((button.text("label").to_owned(), deed))
            })
            .collect();
        let title = props.text_or("title", "More").to_owned();
        self.menu(title, entries)
    }

    /// Asks for words, such as a name. They come back as [`Outcome::Words`], with `what` they are for.
    pub fn ask_words(&mut self, title: &str, label: &str, text: String, what: String) -> Vec<Outcome> {
        self.open(Purpose::Words { title: title.to_owned(), label: label.to_owned(), text, what })
    }

    /// Opens a menu of things to do.
    pub fn menu(&mut self, title: String, entries: Vec<(String, Deed)>) -> Vec<Outcome> {
        if entries.is_empty() {
            return Vec::new();
        }
        (self.hand.title, self.hand.labels) = (title, entries.iter().map(|(label, _)| label.clone()).collect());
        self.open(Purpose::Deeds(entries.into_iter().map(|(_, deed)| deed).collect()))
    }

    /// Does what a node of the page asks for by itself, such as a countdown that ran out.
    pub(crate) fn asked_by(&mut self, node: &str, action: Action) -> Vec<Outcome> {
        let Some(from) = find(&self.now().root, node).cloned() else { return Vec::new() };
        self.does(action, &from)
    }

    /// A key a page can give something to do ([`witty_screens::PAGE_KEYS`]) was pressed. `None`: the page has nothing for
    /// it, and the app does what the key usually does.
    pub fn key(&mut self, key: &str) -> Option<Vec<Outcome>> {
        if self.is_asking() {
            return None;
        }
        let focused = self.focused_node();
        let action = self.now().key_action(&focused, key)?;
        let from = if focused.is_empty() { self.now().root.id.clone() } else { focused };
        Some(self.asked_by(&from, action))
    }

    /// Moves through the guide focus is in: by a page of rows, to an end, or in time. `None`: focus is in no guide, or it
    /// can't go that way.
    pub fn guide_move(&mut self, to: GuideMove) -> Option<Vec<Outcome>> {
        if self.is_asking() {
            return None;
        }
        let focused = self.focused_node();
        let rows = self.rows_in_view(&focused);
        Some(match self.now().guide_move(&focused, to, rows)? {
            GuideGo::Focus(node) => {
                // A row far down isn't laid out yet: the page goes there, and then focus.
                self.hand.seek = Some(node.clone());
                vec![Outcome::Focus(part_id("", &node, ""))]
            }
            GuideGo::Run(action) => self.asked_by(&focused, action),
        })
    }

    fn focused_node(&self) -> String {
        self.hand.at.and_then(|at| self.stop_at(at)).map(|(node, _)| node).unwrap_or_default()
    }

    /// How many rows of the guide around a node the window has room for.
    fn rows_in_view(&self, node: &str) -> usize {
        let scene = &self.sheet.borrow_dependent().scene;
        let high = scene.stops.iter().find(|stop| stop.node == node).map_or(0.0, |stop| stop.rect.h);
        if high <= 0.0 { 1 } else { ((self.space.size.1 * 0.7 / high) as usize).max(1) }
    }

    /// What an action of the page's own does.
    fn does(&mut self, action: Action, from: &Node) -> Vec<Outcome> {
        let target = action.params.text("target").to_owned();
        match (action.kind.as_str(), action.op.as_str()) {
            ("command", "control.open") => {
                let bar = first(&self.now().root, "FilterBar").map(|bar| bar.id.clone());
                match (action.params.text("control"), bar) {
                    ("sort", Some(bar)) => self.open(Purpose::Sort(bar)),
                    ("filter", Some(bar)) => self.open(Purpose::Filters(bar)),
                    ("jump", _) => {
                        let grid = if target.is_empty() { from.props.text("target").to_owned() } else { target };
                        let grid = if grid.is_empty() {
                            first(&self.now().root, "Grid").map(|grid| grid.id.clone()).unwrap_or_default()
                        } else {
                            grid
                        };
                        self.open(Purpose::Jump(grid))
                    }
                    ("view", _) => {
                        let list =
                            find(&self.now().root, &target).is_some_and(|grid| grid.props.text("view") == "list");
                        let view = if list { "grid" } else { "list" };
                        self.edit(|document| {
                            if let Some(grid) = find_mut(&mut document.root, &target) {
                                grid.props.insert("view".into(), view.into());
                            }
                        });
                        let said = if list { "Shown as a grid" } else { "Shown as a list" };
                        vec![Outcome::View { section: target, view: view.into() }, Outcome::Say(said.into())]
                    }
                    (_, _) => vec![Outcome::Say("There is nothing to choose here.".into())],
                }
            }
            ("command", "selectTab") => {
                let tab = ["tab", "id", "value"]
                    .into_iter()
                    .map(|name| action.params.id(name))
                    .find(|tab| !tab.is_empty())
                    .unwrap_or_else(|| from.id.clone());
                vec![Outcome::Query(vec![("tab".into(), tab)])]
            }
            ("overview", _) => {
                self.toggle_overview(&action.to);
                Vec::new()
            }
            ("pause", _) => {
                self.toggle_pause(&action.to);
                Vec::new()
            }
            ("command", "refresh") => vec![Outcome::Again],
            ("command", "section.retry") => vec![Outcome::Items(action.params.text("url").to_owned())],
            _ => {
                let deed = Deed { section: self.section(&from.id), action, ..Deed::default() };
                self.run(deed)
            }
        }
    }

    fn press_control(&mut self, row: &Node) -> Vec<Outcome> {
        let Some(pressed) = control(row) else { return Vec::new() };
        let on = pressed.flag("value", false);
        match pressed.text("type") {
            "switch" | "check" => {
                self.change(&row.id, Value::Bool(!on));
                let mut out = vec![Outcome::Say(if on { "Off" } else { "On" }.into())];
                out.extend(self.save(&row.id));
                out
            }
            "radio" if on => Vec::new(),
            "radio" => {
                self.change(&row.id, Value::Bool(true));
                self.save(&row.id)
            }
            "select" => self.open(Purpose::Select(row.id.clone())),
            "slider" => self.open(Purpose::Slider(row.id.clone())),
            "colour" => self.open(Purpose::Colour { node: row.id.clone(), text: pressed.text("value").to_owned() }),
            "field" if pressed.flag("multiline", false) => {
                let lines = words_of(pressed.get("value")).lines().map(str::to_owned).collect();
                self.open(Purpose::Lines { node: row.id.clone(), lines })
            }
            // Return in a field: what was typed is sent. In a form, on to the next field, or its button.
            _ => {
                let mut out = self.leave_field();
                if let Some((_, _, Some(form))) = place(&self.now().root, &row.id, None) {
                    out.extend(next_field(form, &row.id).map(Outcome::Focus));
                }
                out
            }
        }
    }

    fn submit(&mut self, form: &Node) -> Vec<Outcome> {
        let mut wrong = Vec::new();
        problems(&form.children, &mut wrong);
        if !wrong.is_empty() {
            self.wrong(&wrong);
            return Self::go_to_first(&wrong);
        }
        let Some(mut action) = form.action.as_deref().cloned() else { return Vec::new() };
        action.params.extend(values_of(form));
        let section = self.section(&form.id);
        self.run(Deed { action, section, control: None, form: Some(form.id.clone()) })
    }

    /// Something in the open card was pressed.
    fn press_card(&mut self, part: &str) -> Vec<Outcome> {
        if part == OUTSIDE {
            return self.close();
        }
        let digits = part.trim_end_matches(['-', '+']);
        let Ok(at) = digits.parse::<usize>() else { return Vec::new() };
        let Some(purpose) = self.hand.open.as_ref().map(|open| open.purpose.clone()) else { return Vec::new() };
        let Some(card) = self.card() else { return self.close() };
        match purpose {
            Purpose::Sort(bar) => {
                let Some(sort) = self.bar(&bar).and_then(|bar| bar.props.object("sort")) else { return self.close() };
                let values: Vec<String> = objects(sort, "options").map(|option| option.id("value")).collect();
                let query = match values.get(at) {
                    // The first is what the page does by itself, so it isn't said.
                    Some(value) if at > 0 => vec![("sort".into(), value.clone()), ("desc".into(), String::new())],
                    Some(_) => vec![("sort".into(), String::new()), ("desc".into(), String::new())],
                    None => {
                        let down = sort.flag("desc", false);
                        vec![("desc".into(), if down { "0" } else { "1" }.into())]
                    }
                };
                self.closing(Outcome::Query(query))
            }
            Purpose::Filters(bar) => {
                let fields: Vec<String> = self
                    .bar(&bar)
                    .map(|bar| objects(&bar.props, "fields").map(|field| field.text("id").to_owned()).collect())
                    .unwrap_or_default();
                match fields.get(at) {
                    Some(field) => self.open(Purpose::Field { bar, field: field.clone(), back: true }),
                    None if fields.is_empty() => self.close(),
                    None => {
                        self.closing(Outcome::Query(fields.into_iter().map(|field| (field, String::new())).collect()))
                    }
                }
            }
            Purpose::Field { bar, field, back } => {
                let value = at.checked_sub(1).and_then(|at| {
                    let field = objects(&self.bar(&bar)?.props, "fields").find(|each| each.text("id") == field)?;
                    objects(field, "options").nth(at).map(|option| option.id("value"))
                });
                let value = value.unwrap_or_default();
                // The card of all the fields says the new choice before the page comes back.
                self.edit(|document| {
                    let bar = find_mut(&mut document.root, &bar);
                    let fields = bar.and_then(|bar| bar.props.get_mut("fields")).and_then(Value::as_array_mut);
                    for each in fields.into_iter().flatten().filter_map(Value::as_object_mut) {
                        if each.text("id") == field {
                            each.insert("value".into(), value.as_str().into());
                        }
                    }
                });
                let query = Outcome::Query(vec![(field, value)]);
                if back {
                    let mut out = self.open(Purpose::Filters(bar));
                    out.push(query);
                    return out;
                }
                self.closing(query)
            }
            Purpose::Jump(grid) => {
                let Some(letter) = letters().nth(at) else { return self.close() };
                self.hand.open = None;
                self.hand.jump = Some((grid, letter, 0));
                self.jump_on()
            }
            Purpose::Deeds(deeds) => {
                let mut out = self.close();
                if let Some(deed) = deeds.into_iter().nth(at) {
                    let from = find(&self.now().root, &deed.section).cloned().unwrap_or_default();
                    // A menu may hold what the page does itself, too.
                    match deed.action.op.as_str() {
                        "control.open" | "selectTab" | "refresh" | "section.retry" => {
                            out.extend(self.does(deed.action, &from));
                        }
                        _ => out.extend(self.run(deed)),
                    }
                }
                out
            }
            Purpose::Select(node) => {
                let value = self
                    .bar(&node)
                    .and_then(control)
                    .and_then(|control| objects(control, "options").nth(at)?.get("value").cloned())
                    .unwrap_or(Value::Null);
                self.change(&node, value);
                let mut out = self.close();
                out.extend(self.save(&node));
                out
            }
            Purpose::Slider(node) => match part.chars().next_back() {
                Some('-') => self.slide_by(&node, -1.0).unwrap_or_default(),
                Some('+') => self.slide_by(&node, 1.0).unwrap_or_default(),
                _ => self.close(),
            },
            Purpose::Colour { node, text } => {
                let chosen = match card.items.get(at) {
                    Some(Item::Choice { swatch, .. }) => swatch.clone().unwrap_or_default(),
                    _ => {
                        let text = text.trim();
                        let whole = if text.starts_with('#') { text.to_owned() } else { format!("#{text}") };
                        if picker::hex(&whole).is_none() {
                            return vec![Outcome::Say(
                                "A color is # and six letters or numbers, such as #1e88e5.".into(),
                            )];
                        }
                        whole.to_lowercase()
                    }
                };
                self.change(&node, chosen.into());
                let mut out = self.close();
                out.extend(self.save(&node));
                out
            }
            Purpose::Lines { node, mut lines } => match card.items.get(at) {
                Some(Item::Choice { .. }) if at < lines.len() => self.open(Purpose::Line { node, lines, at }),
                Some(Item::Button { label, .. }) if label == "Add one" => {
                    lines.push(String::new());
                    let at = lines.len() - 1;
                    self.open(Purpose::Line { node, lines, at })
                }
                Some(Item::Button { main: true, .. }) => {
                    self.change(&node, lines.join("\n").into());
                    let mut out = self.close();
                    out.extend(self.save(&node));
                    out
                }
                Some(Item::Button { .. }) => self.close(),
                _ => Vec::new(),
            },
            Purpose::Line { node, mut lines, at: place } => {
                match card.items.get(at) {
                    Some(Item::Button { label, .. }) if label == "Move up" && place > 0 => {
                        lines.swap(place, place - 1);
                        self.open(Purpose::Line { node, lines, at: place - 1 })
                    }
                    Some(Item::Button { label, .. }) if label == "Move down" && place + 1 < lines.len() => {
                        lines.swap(place, place + 1);
                        self.open(Purpose::Line { node, lines, at: place + 1 })
                    }
                    Some(Item::Button { label, .. }) if label == "Remove" => {
                        lines.remove(place);
                        self.open(Purpose::Lines { node, lines })
                    }
                    // Done, or Return in the field.
                    _ => self.close(),
                }
            }
            Purpose::Words { text, what, .. } => {
                let words = text.trim().to_owned();
                match at {
                    2 => self.close(),
                    _ if words.is_empty() => vec![Outcome::Say("Type something first.".into())],
                    _ => self.closing(Outcome::Words { what, words }),
                }
            }
            Purpose::Sure { deed, password, code, phrase, .. } => match card.items.get(at) {
                Some(Item::Button { main: false, .. }) => {
                    let mut out = self.close();
                    if let Some(control) = &deed.control {
                        self.put_back(control);
                    }
                    out.push(Outcome::Say("Cancelled".into()));
                    out
                }
                // Return in a field goes on to the next one.
                Some(Item::Field { .. })
                    if card.items.get(at + 1..).is_some_and(|rest| {
                        rest.iter().any(|item| matches!(item, Item::Field { value, .. } if value.is_empty()))
                    }) =>
                {
                    self.next_in_card(item_id(at), Direction::Down).map(Outcome::Focus).into_iter().collect()
                }
                _ => {
                    let why = if phrase.trim() != deed.action.phrase {
                        "What you typed isn't the same."
                    } else if !deed.action.reauth.is_empty() && password.is_empty() {
                        "Type your password."
                    } else {
                        let mut deed = *deed;
                        let action = &mut deed.action;
                        if !action.reauth.is_empty() {
                            let mut confirm = Map::from_iter([("password".to_owned(), Value::String(password))]);
                            if !code.trim().is_empty() {
                                confirm.insert("code".into(), code.trim().into());
                            }
                            action.params.insert("confirm".into(), Value::Object(confirm));
                        } else {
                            action.params.insert("confirm".into(), true.into());
                        }
                        (action.reauth, action.phrase, action.confirm) = Default::default();
                        return self.closing(Outcome::Run(Box::new(deed)));
                    };
                    if let Some(Open { purpose: Purpose::Sure { problem, .. }, .. }) = &mut self.hand.open {
                        *problem = why.to_owned();
                    }
                    vec![Outcome::Say(why.to_owned())]
                }
            },
        }
    }

    fn closing(&mut self, then: Outcome) -> Vec<Outcome> {
        let mut out = self.close();
        out.push(then);
        out
    }

    /// Words typed (`Some`), or one erased, in a field of the page or of what is open over it. `None`: no field of theirs.
    pub fn type_into(&mut self, id: NodeId, words: Option<&str>) -> Option<Vec<Outcome>> {
        if self.is_asking() {
            let card = self.card()?;
            let at = (0..card.items.len()).find(|at| item_id(*at) == id)?;
            let Item::Field { label, .. } = &card.items[at] else { return None };
            let held = match &mut self.hand.open.as_mut()?.purpose {
                Purpose::Colour { text, .. } | Purpose::Words { text, .. } => text,
                Purpose::Line { lines, at, .. } => lines.get_mut(*at)?,
                Purpose::Sure { password, code, phrase, problem, .. } => {
                    problem.clear();
                    match label.as_str() {
                        "Your password" => password,
                        "Type it here" => phrase,
                        _ => code,
                    }
                }
                _ => return None,
            };
            typed(held, words);
            return Some(Vec::new());
        }
        let (node, part) = self.stop_at(id)?;
        let (row, parent, _) = place(&self.now().root, &node, None)?;
        if row.component == "SearchBox" && part.is_empty() {
            let mut text = row.props.text("query").to_owned();
            let wait = row.props.int("debounceMs", 300).clamp(0, 5000) as u64;
            typed(&mut text, words);
            self.search(&node, text);
            self.hand.due = Some((Instant::now() + Duration::from_millis(wait), Waiting::Search(node)));
            return Some(Vec::new());
        }
        if row.component == "Credits" && part == "find" {
            let mut text = row.props.text("query").to_owned();
            let unasked = text.is_empty();
            typed(&mut text, words);
            // Everyone is asked for first, so no one is missed for not having been sent yet.
            let all = row.props.object("more").map(|more| more.text("url").to_owned());
            let all = all.filter(|url| unasked && !text.is_empty() && !url.is_empty());
            self.search(&node, text);
            return Some(all.into_iter().map(Outcome::Items).collect());
        }
        let field = control(row)?;
        // A list is changed in its card, not typed into as one line.
        if !part.is_empty()
            || !matches!(field.text("type"), "field" | "secret" | "path")
            || field.flag("multiline", false)
        {
            return None;
        }
        if !enabled(row, &parent.children) {
            return Some(Vec::new());
        }
        let mut text = words_of(field.get("value"));
        let (input, most) = (field.text("input").to_owned(), field.int("maxLength", 0));
        let several = field.flag("multiple", false);
        let allowed: Option<String> = words.map(|words| {
            let takes = |c: &char| match input.as_str() {
                "pin" => c.is_ascii_digit(),
                "number" => c.is_ascii_digit() || matches!(c, '-' | '.' | ','),
                _ => !c.is_control(),
            };
            words.chars().filter(takes).collect()
        });
        typed(&mut text, allowed.as_deref());
        if most > 0 {
            text = text.chars().take(most as usize).collect();
        }
        let value = match several {
            true => text.split(", ").map(Value::from).collect(),
            false => Value::String(text),
        };
        self.change(&node, value);
        self.hand.typing = Some(node);
        Some(Vec::new())
    }

    fn search(&mut self, node: &str, words: String) {
        self.edit(|document| {
            if let Some(node) = find_mut(&mut document.root, node) {
                node.props.insert("query".into(), words.as_str().into());
            }
        });
        self.hand.typed = Some((node.to_owned(), words));
    }

    /// Searches for what is in a box now: in place when it names what it searches, else on the search page.
    fn search_now(&mut self, node: &str) -> Vec<Outcome> {
        self.hand.due = None;
        let Some(p) = find(&self.now().root, node).map(|node| &node.props) else { return Vec::new() };
        let words = p.text("query").trim().to_owned();
        if p.text("target").is_empty() {
            return vec![Outcome::Search(words)];
        }
        let least = p.int("minLength", 2).max(0) as usize;
        let short = words.chars().count() < least;
        vec![Outcome::Query(vec![(p.text_or("param", "search").to_owned(), if short { String::new() } else { words })])]
    }

    /// Focus left a field: what was typed in it is sent, when it isn't in a form.
    fn leave_field(&mut self) -> Vec<Outcome> {
        let Some(node) = self.hand.typing.take() else { return Vec::new() };
        let unsent = self.hand.before.iter().find(|(each, _)| *each == node);
        let now = find(&self.now().root, &node).and_then(control).and_then(|control| control.get("value"));
        if unsent.is_some_and(|(_, was)| was.first().map(|(_, value)| value) == now) {
            self.kept(&node);
            return Vec::new();
        }
        self.save(&node)
    }

    /// Whether what was typed in a field is to be sent, now that focus has left it.
    pub(crate) fn note_focus(&mut self, id: NodeId) {
        self.hand.at = Some(id);
        if let Some(typing) = &self.hand.typing
            && part_id("", typing, "") != id
            && !self.is_asking()
        {
            let node = typing.clone();
            self.hand.due = Some((Instant::now(), Waiting::Save(node)));
        }
    }

    /// When [`Page::wake`] has something to do.
    pub fn alarm(&self) -> Option<Instant> {
        if self.filled && self.hand.jump.is_some() {
            return Some(Instant::now());
        }
        let slides = self.hand.slide.filter(|_| !self.is_asking());
        self.hand.due.as_ref().map(|(due, _)| *due).into_iter().chain(slides).chain(self.live_alarm()).min()
    }

    /// Does what was waiting, when its time has come.
    pub fn wake(&mut self, now: Instant) -> Vec<Outcome> {
        let mut out = Vec::new();
        if std::mem::take(&mut self.filled) {
            out.extend(self.jump_on());
        }
        if self.hand.due.as_ref().is_some_and(|(due, _)| *due <= now) {
            match self.hand.due.take() {
                // On a page that searches elsewhere, only Return does.
                Some((_, Waiting::Search(node))) => {
                    let here = find(&self.now().root, &node).is_some_and(|box_| !box_.props.text("target").is_empty());
                    if here {
                        out.extend(self.search_now(&node));
                    }
                }
                Some((_, Waiting::Save(node))) => {
                    let typed = self.hand.typing.as_ref() == Some(&node);
                    out.extend(if typed { self.leave_field() } else { self.save(&node) });
                }
                None => {}
            }
        }
        if self.hand.slide.is_some_and(|due| due <= now) && !self.is_asking() {
            self.hand.slide = None;
            self.turn_slides();
        }
        out.extend(self.live_wake(now));
        out
    }

    /// The grid a stop is a card of, when it is long enough to jump in by letter.
    fn long_grid(&self, id: NodeId) -> Option<String> {
        fn holds<'n>(node: &'n Node, card: &str) -> Option<&'n Node> {
            if node.component == "Grid" && node.children.iter().any(|child| child.id == card) {
                return Some(node);
            }
            node.children.iter().find_map(|child| holds(child, card))
        }
        let (card, _) = self.stop_at(id)?;
        let grid = holds(&self.now().root, &card)?;
        (grid.children.len() >= LONG_GRID || grid.props.object("more").is_some()).then(|| grid.id.clone())
    }

    /// Whether a letter jumps among what is where focus is.
    pub fn long_list(&self, id: NodeId) -> bool {
        !self.is_asking() && self.long_grid(id).is_some()
    }

    /// Goes to the first card of the grid that starts with a letter.
    pub fn jump_to(&mut self, id: NodeId, letter: char) -> Vec<Outcome> {
        let Some(grid) = self.long_grid(id) else { return Vec::new() };
        self.hand.jump = Some((grid, letter.to_ascii_uppercase(), 0));
        self.jump_on()
    }

    /// Opens the letters to jump to, for who has no keyboard.
    pub fn open_jump(&mut self, id: NodeId) -> Vec<Outcome> {
        match self.long_grid(id) {
            Some(grid) => self.open(Purpose::Jump(grid)),
            None => Vec::new(),
        }
    }

    /// On the way to a letter: scrolls to the first card with it, or asks for more of the grid.
    pub fn jump_on(&mut self) -> Vec<Outcome> {
        let Some((id, letter, pages)) = self.hand.jump.take() else { return Vec::new() };
        let Some(grid) = find(&self.now().root, &id) else { return Vec::new() };
        let hit = grid.children.iter().find(|card| letter_of(card.props.text("title")) == letter);
        if let Some(card) = hit.map(|card| card.id.clone()) {
            let to = Outcome::Focus(part_id("", &card, ""));
            self.hand.seek = Some(card);
            return vec![to];
        }
        let more = grid.props.object("more").map_or("", |more| more.text("url")).to_owned();
        if more.is_empty() || pages >= JUMP_PAGES {
            return vec![Outcome::Say(format!("Nothing here starts with {letter}."))];
        }
        self.hand.jump = Some((id, letter, pages + 1));
        vec![Outcome::Items(more)]
    }

    /// The menu of what can be done with what is at a node: a card's, or a row's buttons. `None` when there is nothing.
    /// `admin`: whoever looks may manage the server.
    pub fn context(&mut self, id: NodeId, admin: bool) -> Option<Vec<Outcome>> {
        if self.is_asking() {
            return Some(Vec::new());
        }
        let (node, _) = self.stop_at(id)?;
        let node = find(&self.now().root, &node)?.clone();
        let p = &node.props;
        let section = self.section(&node.id);
        let mut entries: Vec<(String, Deed)> = Vec::new();
        let mut add = |label: &str, action: Action| {
            entries.push((label.to_owned(), Deed { action, section: section.clone(), ..Deed::default() }));
        };
        let title = p.text_or("title", "Options").to_owned();
        if node.component == "Card" {
            let (item, kind, play) = (p.id("itemId"), p.text("kind"), p.id("playId"));
            let watchable = matches!(kind, "movie" | "episode" | "video" | "disc");
            if let Some(action) = node.action.as_deref() {
                add("Open", action.clone());
            }
            if !play.is_empty() {
                add("Play", Action::play(play.as_str()).with("resume", true));
                add("Play from the start", Action::play(play.as_str()).with("resume", false));
                add("Play next", Action::command("queue.next", play.as_str()));
                add("Add to the queue", Action::command("queue.add", play.as_str()));
            }
            if !item.is_empty() && (watchable || kind == "show") {
                add("Add to Watch later", Action::command("watchLater.add", item.as_str()));
            }
            if watchable && !item.is_empty() && item.bytes().all(|byte| byte.is_ascii_digit()) {
                match p.flag("watched", false) {
                    true => add("Mark as not watched", Action::command("watched.clear", item.as_str())),
                    false => add("Mark as watched", Action::command("watched.set", item.as_str())),
                }
            }
            if !item.is_empty() && (watchable || matches!(kind, "show" | "album" | "book" | "game")) {
                add("Add to a collection", Action::navigate(format!("/save-to/{item}")));
                if admin {
                    add("Fix the match", Action::navigate(format!("/manage/match/{item}")));
                }
            }
        }
        // A song, an artist or an album: a row of an album's songs says no kind of its own.
        let music = node.component == "Track"
            || matches!(node.component.as_str(), "Card" | "ListItem")
                && matches!(p.text("kind"), "track" | "artist" | "album");
        if music && !p.id("itemId").is_empty() {
            add("Start a station", Action::command(crate::STATION, p.id("itemId").as_str()));
        }
        for button in objects(p, "actions") {
            if let Some(action) = button.get("action").cloned().and_then(|action| serde_json::from_value(action).ok()) {
                add(button.text("label"), action);
            }
        }
        if entries.is_empty() {
            return None;
        }
        self.hand.at = Some(id);
        Some(self.menu(title, entries))
    }

    // The slides of a hero.

    /// The heroes of the page that have slides to turn: the node, how many, and after how long each goes by itself.
    fn heroes(&self) -> Vec<(String, usize, Option<Duration>)> {
        fn walk(node: &Node, out: &mut Vec<(String, usize, Option<Duration>)>) {
            if node.component == "Hero" && node.children.len() > 1 {
                let every = node
                    .props
                    .num("autoAdvanceSec")
                    .filter(|sec| *sec > 0.0)
                    .map(|sec| Duration::from_secs_f64(sec.clamp(3.0, 120.0)));
                out.push((node.id.clone(), node.children.len(), every));
            }
            node.children.iter().for_each(|child| walk(child, out));
        }
        let mut out = Vec::new();
        walk(&self.now().root, &mut out);
        out
    }

    /// Notes when the slides next turn. They stand still while someone is on one, holds them, or asked for less motion.
    pub(crate) fn time_slides(&mut self) {
        if self.space.reduce_motion || self.view.page > self.space.size.1 {
            self.hand.slide = None;
            return;
        }
        let next = self
            .heroes()
            .into_iter()
            .filter(|(id, ..)| !self.hand.held.contains(id))
            .filter_map(|(_, _, every)| every)
            .min();
        match next {
            None => self.hand.slide = None,
            Some(every) => _ = self.hand.slide.get_or_insert_with(|| Instant::now() + every),
        }
    }

    fn turn_slides(&mut self) {
        let on = self.hand.at.and_then(|at| self.stop_at(at)).map(|(node, _)| node);
        for (id, count, every) in self.heroes() {
            if every.is_some() && !self.hand.held.contains(&id) && on.as_ref() != Some(&id) {
                let slide = self.view.slides.entry(id).or_default();
                *slide = (*slide + 1) % count;
            }
        }
    }

    /// The hero whose slides left or right turns from here: focus is on a button of it, and nothing is further that way.
    pub fn hero_edge(&self, from: NodeId, direction: Direction) -> Option<String> {
        if self.is_asking() || !matches!(direction, Direction::Left | Direction::Right) {
            return None;
        }
        let (node, part) = self.stop_at(from)?;
        self.heroes().iter().find(|(id, ..)| *id == node)?;
        let stops = &self.sheet.borrow_dependent().scene.stops;
        let here = stops.iter().find(|stop| stop.node == node && stop.part == part)?.rect;
        let further = stops.iter().filter(|stop| stop.node != node || stop.part != part).any(|stop| {
            let level = stop.rect.y < here.y + here.h && here.y < stop.rect.y + stop.rect.h;
            let beyond = if direction == Direction::Right { stop.rect.x > here.x } else { stop.rect.x < here.x };
            level && beyond
        });
        (!further).then_some(node)
    }

    fn turn_slide(&mut self, id: &str, on: bool) -> Vec<Outcome> {
        let Some((_, count, _)) = self.heroes().into_iter().find(|(each, ..)| each == id) else { return Vec::new() };
        let now = self.view.slides.get(id).copied().unwrap_or(0);
        self.show_slide(id, if on { now + 1 } else { now + count - 1 })
    }

    fn show_slide(&mut self, id: &str, to: usize) -> Vec<Outcome> {
        let Some((_, count, _)) = self.heroes().into_iter().find(|(each, ..)| each == id) else { return Vec::new() };
        let at = to % count;
        self.view.slides.insert(id.to_owned(), at);
        self.hand.slide = None;
        let title = find(&self.now().root, id)
            .and_then(|hero| hero.children.get(at))
            .map_or("", |slide| slide.props.text("title"));
        vec![Outcome::Say(format!("{title}, {} of {count}", at + 1))]
    }

    /// A swipe along the page turns the slides of the hero in sight. `false` when there is none.
    pub fn swiped(&mut self, on: bool) -> bool {
        if self.is_asking() || self.view.page > self.space.size.1 * 0.5 {
            return false;
        }
        let Some((id, ..)) = self.heroes().into_iter().next() else { return false };
        self.turn_slide(&id, on != self.space.right_to_left);
        true
    }
}

fn letters() -> impl Iterator<Item = char> {
    std::iter::once('#').chain('A'..='Z')
}

/// A slider's ends and how far a step goes.
fn ends(control: &Props) -> (f64, f64, f64) {
    let (min, max) = (control.num("min").unwrap_or(0.0), control.num("max").unwrap_or(100.0));
    (min.min(max), max.max(min), control.num("step").filter(|step| *step > 0.0).unwrap_or(1.0))
}

fn typed(held: &mut String, words: Option<&str>) {
    match words {
        Some(words) => held.push_str(words),
        None => drop(held.pop()),
    }
}

/// The field after this one in a form, or its Save button.
fn next_field(form: &Node, after: &str) -> Option<NodeId> {
    fn walk<'n>(rows: &'n [Node], out: &mut Vec<&'n str>) {
        for row in rows.iter().filter(|row| shown(row, rows)) {
            if enabled(row, rows) && control(row).is_some_and(|c| matches!(c.text("type"), "field" | "secret" | "path"))
            {
                out.push(&row.id);
            }
            walk(&row.children, out);
        }
    }
    let mut fields = Vec::new();
    walk(&form.children, &mut fields);
    let at = fields.iter().position(|id| *id == after)?;
    match fields.get(at + 1) {
        Some(next) => Some(part_id("", next, "")),
        None => form.action.is_some().then(|| part_id("", &form.id, "submit")),
    }
}

fn drop_node(node: &mut Node, id: &str) {
    node.children.retain(|child| child.id != id);
    node.children.iter_mut().for_each(|child| drop_node(child, id));
}

fn renumber(document: &mut Document) {
    let mut order = 0;
    crate::number(&mut document.root, &mut order);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn form(rows: Value) -> Node {
        serde_json::from_value(
            json!({"type": "Form", "id": "form", "action": {"type": "command", "op": "x"}, "children": rows}),
        )
        .unwrap()
    }

    #[test]
    fn a_list_of_words_is_one_to_a_line() {
        let control: Props =
            serde_json::from_value(json!({"type": "field", "multiline": true, "value": "a\nb"})).unwrap();
        let lines: Vec<String> = words_of(control.get("value")).lines().map(str::to_owned).collect();
        assert_eq!(lines, ["a", "b"]);
    }

    #[test]
    fn a_form_says_what_is_wrong_before_it_is_sent() {
        let form = form(json!([
            {"type": "ListItem", "id": "a", "props": {"control": {"type": "field", "name": "a", "required": true, "value": ""}}},
            {"type": "ListItem", "id": "b", "props": {"control": {"type": "field", "name": "b", "input": "number", "max": 9, "value": "12"}}},
            {"type": "ListItem", "id": "c", "props": {"control": {"type": "secret", "name": "c", "required": true, "hasValue": true}}}
        ]));
        let mut wrong = Vec::new();
        problems(&form.children, &mut wrong);
        assert_eq!(wrong.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(values_of(&form)["b"], json!(12));
    }

    #[test]
    fn a_letter_is_the_title_s_without_its_article() {
        assert_eq!((letter_of("The Made-up"), letter_of("an Example"), letter_of("9 Things")), ('M', 'E', '#'));
    }
}
