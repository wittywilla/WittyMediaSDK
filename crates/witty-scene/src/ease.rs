//! What is done to a whole screen once it is drawn, so that every screen is easier on whoever needs it without each
//! one having to remember: controls that have no words take those they show, the chosen one of several is marked by
//! more than its colour, see-through panels are made solid, a system's forced colours replace ours, and a single line
//! that doesn't fit its box is made a little smaller and not cut.

use crate::{Access, Fill, NodeId, Paint, Rect, Rgba, Role, Scene, TextMeasure};

/// The least a single line is shrunk to, as a share of its size.
const LEAST: f32 = 0.7;

/// Colours a system insists on, such as a Windows contrast theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forced {
    pub background: Rgba,
    pub text: Rgba,
    pub highlight: Rgba,
    pub highlight_text: Rgba,
}

#[derive(Clone, Copy, Debug)]
pub struct Ease {
    /// The outline that marks what is chosen.
    pub mark: Rgba,
    pub reduce_transparency: bool,
    pub forced: Option<Forced>,
}

fn inside(outer: Rect, inner: Rect) -> bool {
    let (x, y) = (inner.x + inner.w / 2.0, inner.y + inner.h / 2.0);
    outer.contains(x, y)
}

fn over(top: Rgba, under: Rgba) -> Rgba {
    let a = f32::from(top.0[3]) / 255.0;
    let mix = |at: usize| (f32::from(top.0[at]) * a + f32::from(under.0[at]) * (1.0 - a)).round() as u8;
    Rgba([mix(0), mix(1), mix(2), 255])
}

impl Scene {
    pub fn ease(&mut self, ease: &Ease, text: &mut dyn TextMeasure) {
        self.name_controls();
        self.group_cards();
        self.add_landmarks();
        self.mark_chosen(ease.mark);
        if ease.reduce_transparency {
            self.make_solid();
        }
        if let Some(forced) = ease.forced {
            self.force_colours(forced);
        }
        self.fit_lines(text);
    }

    /// A control with no words of its own says the words drawn on it, so that a screen reader and voice control hear
    /// what is seen.
    pub fn name_controls(&mut self) {
        let unnamed = |node: &crate::Node| {
            (node.focus.is_some() || node.action.is_some())
                && node.access.as_ref().is_none_or(|access| !access.hidden && access.label.trim().is_empty())
        };
        let mut found: Vec<(usize, String)> = Vec::new();
        for (at, node) in self.nodes.iter().enumerate().filter(|(_, node)| unnamed(node)) {
            let mut words: Vec<&str> = Vec::new();
            for other in &self.nodes {
                if other.scroller != node.scroller || other.focus.is_some() || !inside(node.rect, other.rect) {
                    continue;
                }
                let said = match (&other.access, &other.paint) {
                    (Some(access), _) if !access.hidden => access.label.as_str(),
                    (None, Paint::Text { text, .. }) => text.as_str(),
                    _ => continue,
                };
                if !said.trim().is_empty() && !words.contains(&said) {
                    words.push(said);
                }
            }
            if !words.is_empty() {
                found.push((at, words.join(", ")));
            }
        }
        for (at, words) in found {
            match &mut self.nodes[at].access {
                Some(access) => access.label = words,
                empty => *empty = Some(Access::new(Role::Button, words)),
            }
        }
    }

    /// What is drawn on a card or a panel is read inside it, so that it is one stop with its actions under it.
    /// A page of the server's says this itself.
    fn group_cards(&mut self) {
        if self.has(Role::Main) {
            return;
        }
        for at in 0..self.nodes.len() {
            let card = &self.nodes[at];
            let holds = card
                .access
                .as_ref()
                .is_some_and(|access| !access.hidden && matches!(access.role, Role::Group | Role::Region));
            if !holds || card.rect.is_empty() {
                continue;
            }
            let (id, rect, scroller) = (card.id, card.rect, card.scroller);
            for node in &mut self.nodes[at + 1..] {
                if node.scroller == scroller
                    && inside(rect, node.rect)
                    && let Some(access) = &mut node.access
                    && access.role != Role::Alert
                    && access.parent.is_none()
                {
                    access.parent = Some(id);
                }
            }
        }
    }

    fn has(&self, role: Role) -> bool {
        self.nodes.iter().any(|node| node.access.as_ref().is_some_and(|access| access.role == role && !access.hidden))
    }

    /// Every screen has a heading, and its content is its main part.
    fn add_landmarks(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let main = NodeId::of("landmark/main");
        if !self.has(Role::Main) {
            for node in &mut self.nodes {
                if let Some(access) = &mut node.access
                    && access.parent.is_none()
                    && access.role != Role::Navigation
                {
                    access.parent = Some(main);
                }
            }
            let whole = Rect::new(0.0, 0.0, self.size.0, self.size.1);
            self.push("landmark/main", whole, None, Paint::None).access =
                Some(Access::new(Role::Main, self.title.clone()));
            // It comes before what is inside it.
            self.nodes.rotate_right(1);
        }
        if !self.has(Role::Heading) && !self.title.trim().is_empty() {
            let mut access = Access::new(Role::Heading, self.title.clone());
            access.level = 1;
            let at = self.nodes.iter().position(|node| node.id == main).map_or(0, |at| at + 1);
            if at > 0 {
                access.parent = Some(main);
            }
            self.push("landmark/heading", Rect::default(), None, Paint::None).access = Some(access);
            self.nodes[at..].rotate_right(1);
        }
    }

    /// The chosen one of several gets an outline: not only another colour.
    fn mark_chosen(&mut self, mark: Rgba) {
        for node in &mut self.nodes {
            let chosen = node.access.as_ref().is_some_and(|access| match access.role {
                Role::Radio => access.checked == Some(crate::Checked::Yes),
                Role::Tab => access.selected,
                _ => false,
            });
            if let (true, Paint::Box { fill: Fill::Solid(fill), border: border @ None, .. }) = (chosen, &mut node.paint)
                && fill.0[3] > 0
            {
                *border = Some((2.0, mark));
            }
        }
    }

    /// Panels and buttons that show what is under them are made solid. A dimming sheet over the whole window stays.
    fn make_solid(&mut self) {
        let (under, width) = (self.background, self.size.0);
        let under = Rgba([under.0[0], under.0[1], under.0[2], 255]);
        for node in &mut self.nodes {
            if node.rect.w >= width {
                continue;
            }
            if let Paint::Box { fill: Fill::Solid(fill), .. } = &mut node.paint
                && (1..255).contains(&fill.0[3])
            {
                *fill = over(*fill, under);
            }
        }
    }

    /// Ground, words and edges in the system's own colours; pictures stay.
    fn force_colours(&mut self, forced: Forced) {
        let see_through = |alpha: u8, colour: Rgba| Rgba([colour.0[0], colour.0[1], colour.0[2], alpha]);
        if self.background.0[3] > 0 {
            self.background = forced.background;
        }
        self.ring = self.ring.map(|_| forced.highlight);
        // The boxes of what is chosen, for the words on them.
        let mut lit: Vec<(Option<usize>, Rect)> = Vec::new();
        for node in &mut self.nodes {
            let chosen = node
                .access
                .as_ref()
                .is_some_and(|access| access.selected || access.checked == Some(crate::Checked::Yes));
            match &mut node.paint {
                Paint::Box { fill, border, .. } => {
                    let alpha = match fill {
                        Fill::Solid(colour) => colour.0[3],
                        _ => 200,
                    };
                    let ground = if chosen { forced.highlight } else { forced.background };
                    *fill = Fill::Solid(see_through(alpha, ground));
                    *border = border
                        .map(|(wide, _)| (wide, forced.text))
                        .or_else(|| node.action.is_some().then_some((1.0, forced.text)).filter(|_| alpha > 0));
                    if chosen {
                        lit.push((node.scroller, node.rect));
                    }
                }
                Paint::Text { style, .. } => {
                    let on = lit.iter().any(|(scroller, rect)| *scroller == node.scroller && inside(*rect, node.rect));
                    style.color = if on { forced.highlight_text } else { forced.text };
                }
                _ => {}
            }
        }
    }

    /// A single centred line too long for its box, as a button's is, is made smaller before it is cut.
    fn fit_lines(&mut self, text: &mut dyn TextMeasure) {
        for node in &mut self.nodes {
            let width = node.rect.w;
            if let Paint::Text { text: words, style } = &mut node.paint
                // Only words set in the middle of something, such as a button's: a title in a row is cut instead.
                && style.max_lines == 1
                && style.align == crate::Align::Center
                && width > 0.0
                && !words.contains('\n')
            {
                let need = text.measure(words, style, f32::INFINITY).width;
                if need > width {
                    let by = (width / need).max(LEAST);
                    style.size *= by;
                    style.line *= by;
                }
            }
        }
    }

    /// The node of a small control whose pointer target, at least `least` across, holds this point.
    pub(crate) fn near(&self, x: f32, y: f32, least: f32) -> Option<NodeId> {
        let mut best: Option<(f32, NodeId)> = None;
        for node in self.nodes.iter().filter(|node| node.action.is_some()) {
            let (rect, clip) = self.on_screen(node);
            if rect.intersect(&clip).is_empty() || (rect.w >= least && rect.h >= least) {
                continue;
            }
            let (wide, high) = (rect.w.max(least), rect.h.max(least));
            let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            let (dx, dy) = ((x - cx).abs(), (y - cy).abs());
            let far = dx * dx + dy * dy;
            if dx <= wide / 2.0 && dy <= high / 2.0 && best.is_none_or(|(nearest, _)| far < nearest) {
                best = Some((far, node.id));
            }
        }
        best.map(|(_, id)| id)
    }
}
