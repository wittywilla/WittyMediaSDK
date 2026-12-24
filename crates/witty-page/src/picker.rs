//! What opens over a page to choose from, to type in or to answer: a filter's choices, a colour, a folder, the rest of a
//! title's buttons, a question. One card for all of them, so that they look and work alike: the page behind it can't be
//! reached while it is open, focus starts on the choice in force, and Back or a press outside closes it.

use witty_scene::{
    Access, Action, Align, Axis, Checked, EVERYTHING, Enter, Fill, Focus, Keyboard, NodeId, Paint, Range, Rect, Rgba,
    Role, Scene, Scroller, TextMeasure, TextStyle, Theme,
};

use crate::Space;

/// The node its presses are said to be of. No page has one of this name: see [`crate::Page::press`].
pub(crate) const PICKER: &str = "page/picker";
/// The part that is all that lies outside the card.
pub(crate) const OUTSIDE: &str = "outside";

/// Colours to pick from, by name. Sixteen make a grid of four across and four down.
pub const SWATCHES: [(&str, &str); 16] = [
    ("Red", "#d32f2f"),
    ("Orange", "#f57c00"),
    ("Amber", "#ffb300"),
    ("Yellow", "#fdd835"),
    ("Lime", "#afb42b"),
    ("Green", "#388e3c"),
    ("Teal", "#00897b"),
    ("Cyan", "#00acc1"),
    ("Blue", "#1e88e5"),
    ("Indigo", "#3949ab"),
    ("Purple", "#8e24aa"),
    ("Pink", "#d81b60"),
    ("Brown", "#6d4c41"),
    ("Grey", "#757575"),
    ("White", "#ffffff"),
    ("Black", "#000000"),
];

/// The most lines anything in a card has: what it says is never cut.
const LINES: usize = 40;

/// One thing in the card, from the top down.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    /// Only read.
    Words(String),
    /// Something that went wrong.
    Wrong(String),
    /// One of several, or something to do when `on` is `None`.
    Choice {
        label: String,
        on: Option<bool>,
        swatch: Option<String>,
    },
    Field {
        label: String,
        value: String,
        secret: bool,
    },
    Button {
        label: String,
        main: bool,
    },
    Gauge {
        label: String,
        min: f64,
        max: f64,
        step: f64,
        now: f64,
        unit: String,
    },
}

impl Item {
    pub(crate) fn choice(label: impl Into<String>, on: bool) -> Self {
        Self::Choice { label: label.into(), on: Some(on), swatch: None }
    }

    pub(crate) fn deed(label: impl Into<String>) -> Self {
        Self::Choice { label: label.into(), on: None, swatch: None }
    }

    pub(crate) fn main(label: impl Into<String>) -> Self {
        Self::Button { label: label.into(), main: true }
    }

    pub(crate) fn button(label: impl Into<String>) -> Self {
        Self::Button { label: label.into(), main: false }
    }

    pub(crate) fn stops(&self) -> bool {
        !matches!(self, Self::Words(_) | Self::Wrong(_))
    }
}

/// What a card looks like. What it is for is the page's to know.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub(crate) title: String,
    pub(crate) items: Vec<Item>,
    /// Which item has focus when it opens.
    pub(crate) start: usize,
}

impl Card {
    /// Of a list with one chosen: focus starts on that one.
    pub(crate) fn new(title: impl Into<String>, items: Vec<Item>) -> Self {
        let chosen = items.iter().position(|item| matches!(item, Item::Choice { on: Some(true), .. }));
        let start = chosen.or_else(|| items.iter().position(Item::stops)).unwrap_or(0);
        Self { title: title.into(), items, start }
    }

    pub(crate) fn first(&self) -> NodeId {
        item_id(self.start)
    }
}

pub(crate) fn item_id(at: usize) -> NodeId {
    NodeId::of(&format!("{PICKER}/{at}"))
}

fn control(part: String) -> Option<Action> {
    Some(Action::Control { node: PICKER.into(), part })
}

/// A number as people write it: no more decimals than it has.
pub(crate) fn number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    format!("{rounded}")
}

pub(crate) fn with_unit(value: f64, unit: &str) -> String {
    if unit.is_empty() { number(value) } else { format!("{} {unit}", number(value)) }
}

pub(crate) fn hex(text: &str) -> Option<Rgba> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some(Rgba([byte(0)?, byte(2)?, byte(4)?, 255]))
}

/// Draws the card over a finished scene. Nothing under it can be reached, pressed or read while it is there.
pub(crate) fn draw(
    card: &Card,
    scene: &mut Scene,
    before: Option<&Scene>,
    (space, theme): (&Space, &Theme),
    text: &mut dyn TextMeasure,
) {
    for node in &mut scene.nodes {
        (node.focus, node.action, node.access) = (None, None, None);
    }
    let (secondary, border) = match space.high_contrast {
        true => (theme.text, theme.text),
        false => (theme.text_secondary, theme.border),
    };
    let weight = |weight: u16| if space.bold_text { (weight + 200).min(900) } else { weight };
    let style = |size: f32, color: Rgba, heavy: u16| {
        let mut style = TextStyle::new(size, color);
        style.weight = weight(heavy);
        style
    };
    let (width, height) = space.size;
    let insets = &space.insets;
    let size = (height / 45.0).clamp(16.0, 30.0) * space.text_scale;
    let free = width - insets.left - insets.right;
    // Large letters don't make the room around them larger than a small screen has.
    let pad = size.min(free * 0.05);
    let wide = (free - pad * 2.0).min(size * 26.0);
    let (gap, line) = (size * 0.4, (size * 2.8).max(space.min_target));
    // How high a field is, and how large a gauge's two buttons are.
    let tall = (size * 2.6).max(space.min_target);
    let inner = wide - pad * 2.0;

    let title = style(size * 1.25, theme.text, 700).lines(LINES);
    let title_h =
        if card.title.is_empty() { 0.0 } else { text.measure(&card.title, &title, inner).height + size * 0.8 };
    // A title that would take the room of what is under it scrolls with it.
    let scrolls = title_h > height * 0.3;
    let (head, over) = if scrolls { (0.0, title_h) } else { (title_h, 0.0) };
    let mark = size * 1.4;
    let named = style(size * 0.85, secondary, 400).lines(LINES);
    let mut told_style = style(size, theme.text, 700).lines(LINES);
    told_style.align = Align::Center;
    let mut pressed = style(size, theme.text, 700).lines(LINES);
    pressed.align = Align::Center;
    // How high the words over a field or a gauge are, with the room under them.
    let above: Vec<f32> = card
        .items
        .iter()
        .map(|item| match item {
            Item::Field { label, .. } => (text.measure(label, &named, inner).height + size * 0.2).max(size * 1.4),
            Item::Gauge { now, unit, .. } => {
                (text.measure(&with_unit(*now, unit), &told_style, inner).height + size * 0.4).max(size * 1.8)
            }
            _ => 0.0,
        })
        .collect();
    let heights: Vec<f32> = card
        .items
        .iter()
        .zip(&above)
        .map(|(item, above)| match item {
            Item::Words(words) => text.measure(words, &style(size, theme.text, 400).lines(LINES), inner).height,
            Item::Wrong(words) => text.measure(words, &style(size, theme.danger, 400).lines(LINES), inner).height,
            Item::Choice { label, .. } => {
                let words = text.measure(label, &style(size, theme.text, 700).lines(LINES), inner - mark - size * 2.0);
                (words.height + size * 1.4).max(line)
            }
            Item::Field { .. } => above + tall,
            Item::Button { label, .. } => {
                (text.measure(label, &pressed, inner - size * 1.6).height + size * 1.4).max(line)
            }
            Item::Gauge { .. } => above + size * 0.2 + tall,
        })
        .collect();
    let content = over + heights.iter().sum::<f32>() + gap * card.items.len().saturating_sub(1) as f32;
    let most = (height - insets.top - insets.bottom - size * 2.0 - head - pad * 2.0).max(line);
    // A field that is typed in first is in the upper half, where no on-screen keyboard is.
    let first = matches!(card.items.get(card.start), Some(Item::Field { .. }));
    let most = if first { most.min(height * 0.55 - insets.top - size - head - pad).max(line) } else { most };
    let shown = content.min(most);
    let high = head + shown + pad * 2.0;
    // One that is typed in is high up, so that an on-screen keyboard covers none of it.
    let typed = card.items.iter().any(|item| matches!(item, Item::Field { .. }));
    let x = insets.left + (free - wide) / 2.0;
    let middle = insets.top + (height - insets.top - insets.bottom - high) / 2.0;
    let y = if typed { insets.top + size } else { middle.max(insets.top + size) };

    let all = Rect::new(0.0, 0.0, width, height);
    let shade = Paint::Box { fill: Fill::Solid(Rgba([0, 0, 0, 150])), radius: 0.0, border: None };
    let outside = scene.push(&format!("{PICKER}/{OUTSIDE}"), all, None, shade);
    outside.action = control(OUTSIDE.into());
    outside.access = Some(Access::new(Role::Button, "Close"));
    let box_ = Rect::new(x, y, wide, high);
    let ground = Paint::Box { fill: Fill::Solid(theme.card), radius: size * 0.8, border: Some((1.0, border)) };
    // Pressing the card itself does nothing, so that only what is outside it closes it.
    let backing = scene.push(&format!("{PICKER}/card"), box_, None, ground);
    backing.action = control(String::new());
    backing.access = Some(Access::hidden());
    let several = card.items.iter().any(|item| matches!(item, Item::Choice { on: Some(_), .. }));
    let holder = NodeId::of(&format!("{PICKER}/list"));
    let view = Rect::new(x, y + pad + head, wide, shown);
    let role = if several { Role::RadioGroup } else { Role::Group };
    scene.push(&format!("{PICKER}/list"), view, None, Paint::None).access =
        Some(Access::new(role, card.title.as_str()));

    let tops: Vec<f32> = heights
        .iter()
        .scan(over, |top, high| {
            let at = *top;
            *top += high + gap;
            Some(at)
        })
        .collect();
    let furthest = (content - shown).max(0.0);
    // Opened, the item focus starts on is in the middle; after that it is scrolled as the person left it.
    let start = tops.get(card.start).copied().unwrap_or(0.0) - (shown - line) / 2.0;
    // Over a field that is in sight are its words, as many as there is room for.
    let start = if first { start.max(tops[card.start] + heights[card.start] - shown) } else { start };
    let kept = before.and_then(|before| before.scrollers.iter().find(|scroller| scroller.id == holder));
    scene.scrollers.push(Scroller {
        id: holder,
        parent: None,
        viewport: view,
        axis: Axis::Vertical,
        content,
        offset: kept.map_or(start, |kept| kept.offset).clamp(0.0, furthest),
        margin: size,
        reversed: false,
        covers: EVERYTHING,
    });
    let list = Some(scene.scrollers.len() - 1);
    if !card.title.is_empty() {
        let high = title_h - size * 0.8;
        let (at, inside) = match scrolls {
            true => (Rect::new(pad, 0.0, inner, high), list),
            false => (Rect::new(x + pad, y + pad, inner, high), None),
        };
        scene
            .push(&format!("{PICKER}/title"), at, inside, Paint::Text { text: card.title.clone(), style: title })
            .access = Some(Access::new(Role::Heading, card.title.as_str()));
    }
    let count = card.items.iter().filter(|item| matches!(item, Item::Choice { .. })).count();
    let mut place = 0;
    for (at, item) in card.items.iter().enumerate() {
        let rect = Rect::new(pad, tops[at], inner, heights[at]);
        let key = format!("{PICKER}/{at}");
        let focus = Some(Focus { order: at as u32 + 1, group: None });
        let within = |mut access: Access| {
            access.parent = Some(holder);
            Some(access)
        };
        // The mark of a row stands at its start as the language is read, and its words after it.
        let sides = |rect: Rect, lead: f32| {
            let words = Rect::new(
                rect.x + if space.right_to_left { size * 0.8 } else { lead },
                rect.y,
                rect.w - lead - size * 0.8,
                rect.h,
            );
            let mark_x = if space.right_to_left { rect.right() - lead + size * 0.5 } else { rect.x + size * 0.8 };
            (words, mark_x)
        };
        let lines = |scene: &mut Scene, text: &mut dyn TextMeasure, words: &str, style: TextStyle, rect: Rect| {
            let high = text.measure(words, &style, rect.w).height;
            let at = Rect::new(rect.x, rect.y + (rect.h - high) / 2.0, rect.w, high);
            scene.push(&format!("{key}/words"), at, list, Paint::Text { text: words.to_owned(), style });
        };
        match item {
            Item::Words(words) => {
                let style = style(size, theme.text, 400).lines(LINES);
                scene.push(&key, rect, list, Paint::Text { text: words.clone(), style }).access =
                    within(Access::new(Role::Text, words.as_str()));
            }
            Item::Wrong(words) => {
                let style = style(size, theme.danger, 400).lines(LINES);
                scene.push(&key, rect, list, Paint::Text { text: words.clone(), style }).access =
                    within(Access::new(Role::Alert, words.as_str()));
            }
            Item::Choice { label, on, swatch } => {
                let set = *on == Some(true);
                let role = if on.is_some() { Role::Radio } else { Role::Button };
                let mut access = Access::new(role, label.as_str());
                access.checked = on.map(Checked::from);
                place += 1;
                access.place = Some((place, count));
                let edge = if set { Some((2.0, theme.accent)) } else { None };
                let paint = Paint::Box { fill: Fill::Solid(theme.background), radius: size * 0.5, border: edge };
                let node = scene.push(&key, rect, list, paint);
                (node.focus, node.action, node.access) = (focus, control(at.to_string()), within(access));
                let lead = if on.is_some() || swatch.is_some() { size * 0.8 + mark + size * 0.5 } else { size * 0.8 };
                let (words, mark_x) = sides(rect, lead);
                let side = size * 1.1;
                let spot = Rect::new(mark_x, rect.y + (rect.h - side) / 2.0, side, side);
                if let Some(colour) = swatch {
                    let fill = hex(colour).unwrap_or(theme.background);
                    let paint = Paint::Box { fill: Fill::Solid(fill), radius: side * 0.2, border: Some((2.0, border)) };
                    scene.push(&format!("{key}/swatch"), spot, list, paint);
                } else if set {
                    scene.push(
                        &format!("{key}/on"),
                        spot,
                        list,
                        Paint::Icon { name: "check".into(), color: theme.accent },
                    );
                }
                let heavy = if set { 700 } else { 400 };
                lines(scene, text, label, style(size, theme.text, heavy).lines(LINES), words);
            }
            Item::Field { label, value, secret } => {
                let small = Rect { h: above[at] - size * 0.2, ..rect };
                let paint = Paint::Text { text: label.clone(), style: named };
                scene.push(&format!("{key}/label"), small, list, paint);
                let count = value.chars().count();
                let (shown, spoken) = match secret {
                    true => ("•".repeat(count), format!("{count} characters")),
                    false => (value.clone(), value.clone()),
                };
                let field = Rect::new(rect.x, rect.y + above[at], rect.w, tall);
                let ground = Fill::Solid(theme.background);
                let paint = Paint::Box { fill: ground, radius: size * 0.5, border: Some((1.0, border)) };
                let node = scene.push(&key, field, list, paint);
                (node.focus, node.action) = (focus, control(at.to_string()));
                let keyboard = if *secret { Keyboard::Password } else { Keyboard::Plain };
                let access = Access::new(Role::TextField, label.as_str()).typing(keyboard, Enter::Done);
                node.access = within(access.value(spoken));
                let inside = Rect::new(
                    field.x + size * 0.8,
                    field.y + (tall - size * 1.3) / 2.0,
                    field.w - size * 1.6,
                    size * 1.3,
                );
                let paint = Paint::Text { text: shown, style: style(size, theme.text, 400) };
                scene.push(&format!("{key}/value"), inside, list, paint);
            }
            Item::Button { label, main } => {
                let (fill, ink) = if *main { (theme.accent, theme.on_accent) } else { (theme.background, theme.text) };
                let paint = Paint::Box { fill: Fill::Solid(fill), radius: rect.h / 2.0, border: None };
                let node = scene.push(&key, rect, list, paint);
                (node.focus, node.action) = (focus, control(at.to_string()));
                node.access = within(Access::new(Role::Button, label.as_str()));
                let style = TextStyle { color: ink, ..pressed };
                let words = Rect::new(rect.x + size * 0.8, rect.y, rect.w - size * 1.6, rect.h);
                lines(scene, text, label, style, words);
            }
            Item::Gauge { label, min, max, step, now, unit } => {
                let words = Rect { h: above[at] - size * 0.4, ..rect };
                let said = told_style;
                let told = with_unit(*now, unit);
                scene.push(&format!("{key}/now"), words, list, Paint::Text { text: told.clone(), style: said });
                let (side, foot) = (tall, rect.y + above[at]);
                let track = Rect::new(rect.x + side + gap, foot, rect.w - (side + gap) * 2.0, side);
                let ends = [("-", "−", rect.x), ("+", "+", rect.right() - side)];
                for (part, sign, left) in ends {
                    let box_ = Rect::new(left, foot, side, side);
                    let paint = Paint::Box { fill: Fill::Solid(theme.background), radius: side / 2.0, border: None };
                    // For a finger: to a screen reader, and with keys, the slider between them is stepped itself.
                    scene.push(&format!("{key}/{part}"), box_, list, paint).action = control(format!("{at}{part}"));
                    lines(scene, text, sign, said, box_);
                }
                let part = if max > min { ((now - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
                let node = scene.push(&key, track, list, Paint::None);
                (node.focus, node.action) = (focus, control(at.to_string()));
                let mut access = Access::new(Role::Slider, label.as_str()).value(told);
                access.range = Some(Range { min: *min, max: *max, now: *now, step: Some(*step) });
                node.access = within(access);
                let bar = Rect::new(track.x, track.y + side / 2.0 - 3.0, track.w, 6.0);
                let paint = |fill: Rgba, radius: f32| Paint::Box { fill: Fill::Solid(fill), radius, border: None };
                scene.push(&format!("{key}/bar"), bar, list, paint(border, 3.0));
                scene.push(&format!("{key}/full"), Rect { w: bar.w * part, ..bar }, list, paint(theme.accent, 3.0));
                let knob = Rect::new(
                    track.x + track.w * part - size * 0.6,
                    track.y + side / 2.0 - size * 0.6,
                    size * 1.2,
                    size * 1.2,
                );
                scene.push(&format!("{key}/knob"), knob, list, paint(theme.accent, size * 0.6));
            }
        }
        if item.stops() {
            // What has focus wears a ring, as every stop of the page does.
            let around = match item {
                Item::Field { .. } => Rect::new(rect.x, rect.y + above[at], rect.w, tall),
                Item::Gauge { .. } => {
                    Rect::new(rect.x + tall + gap, rect.y + above[at], rect.w - (tall + gap) * 2.0, tall)
                }
                _ => rect,
            };
            let radius = if matches!(item, Item::Button { .. }) { around.h / 2.0 } else { size * 0.5 };
            let ring = Paint::Box { fill: Fill::Solid(Rgba([0, 0, 0, 0])), radius, border: Some((3.0, theme.focus)) };
            let node = scene.push(&format!("{key}/ring"), around, list, ring);
            node.when = witty_scene::When::Focused(item_id(at));
        }
    }
    scene.default_focus = Some(card.first());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_pressed_in_a_card_has_the_least_size_an_app_asks_for() {
        let gauge = Item::Gauge { label: "Size".into(), min: 0.0, max: 9.0, step: 1.0, now: 4.0, unit: String::new() };
        let field = Item::Field { label: "Name".into(), value: String::new(), secret: false };
        let card =
            Card::new("Card", vec![Item::choice("One", true), field, gauge, Item::main("Save"), Item::button("No")]);
        let theme = crate::app_theme(&witty_screens::scene::Theme::sample());
        let space = Space { size: (900.0, 700.0), min_target: 60.0, ..Space::default() };
        let mut scene = Scene::new("Page", space.size, &theme);
        draw(&card, &mut scene, None, (&space, &theme), &mut witty_text::Text::default());
        let pressed: Vec<Rect> = scene
            .nodes
            .iter()
            .filter(|node| node.action.is_some() && node.scroller.is_some())
            .map(|node| node.rect)
            .collect();
        assert!(pressed.len() >= 5, "{pressed:?}");
        for (at, a) in pressed.iter().enumerate() {
            assert!(a.w >= 59.9 && a.h >= 59.9, "{a:?}");
            for b in &pressed[at + 1..] {
                let apart = a.right() <= b.x + 0.5
                    || b.right() <= a.x + 0.5
                    || a.bottom() <= b.y + 0.5
                    || b.bottom() <= a.y + 0.5;
                // The gauge itself is pressed between and around its two buttons.
                let within = |a: &Rect, b: &Rect| a.y >= b.y - 0.5 && a.bottom() <= b.bottom() + 0.5 && a.w < b.w;
                assert!(apart || within(a, b) || within(b, a), "{a:?} {b:?}");
            }
        }
    }
}
