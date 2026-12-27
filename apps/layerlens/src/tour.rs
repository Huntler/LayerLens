//! Guided tutorials: small cards with an arrow next to one element of the window, from element to element.
//! The user can throw a tutorial away at any time.

use std::time::Instant;

use egui::{
    Align, Align2, Area, Color32, CursorIcon, Frame, Id, Key, LayerId, Margin, Modifiers, Order, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::theme::{self, Icon, Type, tok};

/// The width of the card, with its frame.
const CARD_W: f32 = 320.0;
/// The inner margin of the card.
const MARGIN: f32 = 16.0;
/// The gap between the card and the element.
const GAP: f32 = 14.0;
/// The card is kept this far inside the screen.
const EDGE: f32 = 12.0;
/// The ring is this much wider than the element.
const RING: f32 = 4.0;
/// How many frames an element may be missing before its step is skipped.
const WAIT: u32 = 20;
/// The ring breathes for this long, one breath every `BREATH` seconds.
const BREATH_FOR: f32 = 5.0;
const BREATH: f32 = 1.6;
/// The ring never gets fainter than this while it breathes.
const LOW: f32 = 0.35;
/// The half width of the arrow, and how far it reaches from the card.
const ARROW: f32 = 6.0;
/// The link below the buttons.
const NEVER: &str = "Don't show tutorials";

/// The elements a tutorial can point at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Spot {
    Open,
    Samples,
    Steps,
    Settings,
    Help,
    File,
    Filaments,
    Layers,
    Show,
    Picture,
    AsPrinted,
    Next,
    CheckButton,
    Verdict,
    Flaws,
    Goals,
    Optimize,
    Scenes,
    Light,
    Lens,
    SaveImage,
    Calibrate,
    Printer,
}

/// One card: the element it points at (none for a plain card), its title and its text.
pub struct Step {
    pub spot: Option<Spot>,
    pub title: &'static str,
    pub text: &'static str,
}

/// A tutorial: a name, for "do not show it again", and its steps.
pub struct Tour {
    pub id: &'static str,
    pub steps: &'static [Step],
}

/// Where the card lies next to its element, or in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Right,
    Below,
    Left,
    Above,
    /// No side fits: the card lies in the element.
    Inside,
}

/// What the user did with the tutorial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Read to the end or thrown away: do not show it again.
    Done(&'static str),
    /// No tutorial shall show up by itself any more.
    NoMore(&'static str),
}

/// What the card, the keys or a click on the element did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Stay,
    Next,
    Back,
    /// The ×, GOT IT or Escape.
    Close,
    /// "Don't show tutorials".
    Never,
}

/// A running tutorial: which tour and which step, where the elements are in this frame, and how big the card
/// was in the last frame.
pub struct Guide {
    tour: Option<&'static Tour>,
    index: usize,
    /// Where the elements were drawn in this frame.
    marks: Vec<(Spot, Rect)>,
    /// The size of the card in the last frame.
    card: Vec2,
    /// False in the first frame of a step, when the card is still measured.
    measured: bool,
    /// How many frames in a row the element of the step is missing.
    missing: u32,
    /// True after BACK: missing steps are then skipped backwards.
    backwards: bool,
    /// When the step began: the ring breathes for the first seconds.
    began: Instant,
}

impl Default for Guide {
    fn default() -> Self {
        Self { tour: None, index: 0, marks: Vec::new(), card: Vec2::ZERO, measured: false, missing: 0, backwards: false, began: Instant::now() }
    }
}

impl Guide {
    /// Forgets where the elements were. Called at the start of every frame.
    pub fn begin_frame(&mut self) {
        self.marks.clear();
    }

    /// An element was drawn at `rect`. Rects that are empty, not finite or invisible do not count. Two of the
    /// same element are joined.
    pub fn mark(&mut self, spot: Spot, rect: Rect) {
        if !rect.is_finite() || !rect.is_positive() {
            return;
        }
        match self.marks.iter_mut().find(|(s, _)| *s == spot) {
            Some((_, r)) => *r = r.union(rect),
            None => self.marks.push((spot, rect)),
        }
    }

    /// Shows `tour` from its first step.
    pub fn start(&mut self, tour: &'static Tour) {
        self.tour = Some(tour);
        self.index = 0;
        self.backwards = false;
        self.begin_step();
    }

    /// Stops the tutorial; nothing of it is shown any more.
    pub fn stop(&mut self) {
        self.tour = None;
    }

    /// The name of the running tutorial.
    pub fn running(&self) -> Option<&'static str> {
        self.tour.map(|t| t.id)
    }

    /// Draws the card of the step now, the ring around its element and the dimmed rest of the window. Called
    /// last in the frame, after every element has marked itself. Gives an event when the tutorial is over.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Event> {
        let tour = self.tour?;
        match keys(ctx) {
            Act::Close => return Some(self.end(Event::Done(tour.id))),
            Act::Next => {
                self.move_step(false);
            }
            Act::Back => {
                self.move_step(true);
            }
            Act::Never => return Some(self.end(Event::NoMore(tour.id))),
            Act::Stay => {}
        }
        let screen = ctx.content_rect();
        loop {
            if !self.live(tour) {
                return Some(self.end(Event::Done(tour.id)));
            }
            let Some((spot, rect)) = self.element(tour, screen) else {
                self.missing += 1;
                if self.missing < WAIT {
                    // The element may come a frame late: wait for it, and paint nothing.
                    ctx.request_repaint();
                    return None;
                }
                if !self.move_step(self.backwards) {
                    return Some(self.end(Event::Done(tour.id)));
                }
                continue;
            };
            self.missing = 0;
            return self.face(ctx, tour, &tour.steps[self.index], spot, rect);
        }
    }

    /// Ends the tutorial with `event`.
    fn end(&mut self, event: Event) -> Event {
        self.tour = None;
        event
    }

    /// The tour still has a step to show.
    fn live(&self, tour: &Tour) -> bool {
        self.index < tour.steps.len()
    }

    /// The element of the step now and its rect, when it is on the screen. A step without one has an empty rect.
    fn element(&self, tour: &Tour, screen: Rect) -> Option<(Option<Spot>, Rect)> {
        let Some(spot) = tour.steps.get(self.index)?.spot else { return Some((None, Rect::from_center_size(screen.center(), Vec2::ZERO))) };
        let (_, rect) = self.marks.iter().find(|(s, _)| *s == spot)?;
        overlap(*rect, screen).then_some((Some(spot), rect.intersect(screen)))
    }

    /// Goes one step in the given direction, and forgets the card of the step that was shown. False when
    /// there is no step in that direction.
    fn move_step(&mut self, backwards: bool) -> bool {
        if backwards {
            if self.index == 0 {
                return false;
            }
            self.index -= 1;
            self.backwards = true;
        } else {
            self.index += 1;
            self.backwards = false;
        }
        self.begin_step();
        true
    }

    /// Forgets the card and the waiting of the step that begins now.
    fn begin_step(&mut self) {
        self.measured = false;
        self.missing = 0;
        self.began = Instant::now();
    }

    /// The card of one step, with its ring and arrow.
    fn face(&mut self, ctx: &egui::Context, tour: &'static Tour, step: &Step, spot: Option<Spot>, rect: Rect) -> Option<Event> {
        let screen = ctx.content_rect();
        let hole = rect.expand(RING);
        let (pos, side) = place(screen, rect, self.card);
        let card = Rect::from_min_size(pos, self.card);
        // Below the card, which is an area in the foreground: a painter of the foreground would lie over it.
        let mut p = ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("tour-mark")));
        dim(&p, screen, if spot.is_some() { hole } else { rect });
        if spot.is_some() {
            if ring(&mut p, hole, self.began.elapsed().as_secs_f32()) {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
            if self.measured {
                arrow(&mut p, side, card, rect);
            }
        }
        let mut act = self.body(ctx, tour, step, pos);
        if act == Act::Stay && pressed(ctx, spot, rect, card) {
            // The user did what the card says.
            act = Act::Next;
        }
        match act {
            Act::Close => Some(self.end(Event::Done(tour.id))),
            Act::Never => Some(self.end(Event::NoMore(tour.id))),
            Act::Next => {
                self.move_step(false);
                None
            }
            Act::Back => {
                self.move_step(true);
                None
            }
            Act::Stay => None,
        }
    }

    /// The card itself. In the first frame of a step it is laid out invisible and a repaint is asked for, so
    /// that it does not jump when its size is known.
    fn body(&mut self, ctx: &egui::Context, tour: &'static Tour, step: &Step, pos: Pos2) -> Act {
        let measured = self.measured;
        let count = if tour.steps.len() > 1 { format!("{} OF {}", self.index + 1, tour.steps.len()) } else { "TIP".to_string() };
        let (first, last) = (self.index == 0, self.index + 1 == tour.steps.len());
        let frame = Frame::NONE
            .fill(tok::BG)
            .stroke(Stroke::new(1.0, tok::ACCENT))
            .inner_margin(Margin::same(MARGIN as i8))
            .shadow(ctx.global_style().visuals.popup_shadow);
        let shown = Area::new(Id::unique(("tour-card", tour.id))).order(Order::Foreground).fixed_pos(pos).constrain(false).show(ctx, |ui| {
            if !measured {
                ui.set_opacity(0.0);
            }
            frame
                .show(ui, |ui| {
                    ui.set_width(CARD_W - 2.0 * MARGIN);
                    let mut act = head(ui, &count);
                    title(ui, step);
                    ui.add_space(8.0);
                    act = last_of(act, feet(ui, first, last));
                    last_of(act, never(ui))
                })
                .inner
        });
        self.card = shown.response.rect.size();
        if !measured {
            self.measured = true;
            ctx.request_repaint();
            return Act::Stay;
        }
        shown.inner
    }
}

/// The keys of the tutorial, consumed so that nothing else reacts to them.
fn keys(ctx: &egui::Context) -> Act {
    if typing(ctx) {
        return Act::Stay;
    }
    let (escape, next, back) = ctx.input(|i| {
        if !i.modifiers.is_none() {
            return (false, false, false);
        }
        (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter) || i.key_pressed(Key::ArrowRight), i.key_pressed(Key::ArrowLeft))
    });
    if !escape && !next && !back {
        return Act::Stay;
    }
    ctx.input_mut(|i| {
        for k in [Key::Escape, Key::Enter, Key::ArrowRight, Key::ArrowLeft] {
            i.consume_key(Modifiers::NONE, k);
        }
    });
    if escape {
        Act::Close
    } else if back {
        Act::Back
    } else {
        Act::Next
    }
}

/// True while a widget of the app has the focus: here that is a text field or a slider, so the keys belong
/// to it and not to the tutorial.
fn typing(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused().is_some())
}

/// True when the rects overlap by at least 8 points in both directions.
fn overlap(a: Rect, b: Rect) -> bool {
    let i = a.intersect(b);
    i.is_positive() && i.width() >= 8.0 && i.height() >= 8.0
}

/// Where a card of size `card` lies next to `spot` inside `screen`: at the right, below, at the left or above
/// of it with a gap of 14, the first that fits in the screen shrunk by 12. Centred on the element along the
/// other axis, then pushed into the screen. An empty `spot` stands for no element: then the card lies in the
/// middle of the screen. Pure, so that the tests can check every side.
fn place(screen: Rect, spot: Rect, card: Vec2) -> (Pos2, Side) {
    if !spot.is_positive() {
        return (screen.center() - card * 0.5, Side::Inside);
    }
    let area = screen.shrink(EDGE);
    let x = |centre: f32| centred(centre, card.x, area.min.x, area.max.x);
    let y = |centre: f32| centred(centre, card.y, area.min.y, area.max.y);
    let sides = [
        (Side::Right, Pos2::new(spot.max.x + GAP, y(spot.center().y))),
        (Side::Below, Pos2::new(x(spot.center().x), spot.max.y + GAP)),
        (Side::Left, Pos2::new(spot.min.x - GAP - card.x, y(spot.center().y))),
        (Side::Above, Pos2::new(x(spot.center().x), spot.min.y - GAP - card.y)),
    ];
    sides.into_iter().find(|(_, pos)| area.contains_rect(Rect::from_min_size(*pos, card))).map_or_else(
        // No side fits: the card lies in the element, at its bottom centre.
        || (Pos2::new(spot.center().x - card.x * 0.5, spot.max.y - card.y), Side::Inside),
        |(side, pos)| (pos, side),
    )
}

/// The top left corner of a box of size `len` whose middle is at `centre`, pushed into `[lo, hi]`.
fn centred(centre: f32, len: f32, lo: f32, hi: f32) -> f32 {
    let room = hi - lo - len;
    if room <= 0.0 { lo } else { (centre - len * 0.5).clamp(lo, lo + room) }
}

/// `v` between `lo` and `hi`, also when the two are turned around.
fn between(v: f32, lo: f32, hi: f32) -> f32 {
    if lo <= hi { v.clamp(lo, hi) } else { (lo + hi) * 0.5 }
}

/// Dims everything outside the ring, with four rects that do not overlap. A layer painter takes no input, so the
/// whole app stays usable.
fn dim(p: &Painter, screen: Rect, hole: Rect) {
    let bands = [
        Rect::from_two_pos(screen.min, Pos2::new(screen.max.x, hole.min.y)),
        Rect::from_two_pos(Pos2::new(screen.min.x, hole.max.y), screen.max),
        Rect::from_min_max(Pos2::new(screen.min.x, hole.min.y), Pos2::new(hole.min.x, hole.max.y)),
        Rect::from_min_max(Pos2::new(hole.max.x, hole.min.y), Pos2::new(screen.max.x, hole.max.y)),
    ];
    for band in bands {
        let r = band.intersect(screen);
        if r.is_positive() {
            p.rect_filled(r, 0.0, Color32::from_black_alpha(90));
        }
    }
}

/// The ring around the element. Its opacity rises and falls (sine, 1.6 s) for the first `BREATH_FOR` seconds
/// of a step and stands still after that, so that the app does not repaint for ever. True while it breathes.
fn ring(p: &mut Painter, hole: Rect, age: f32) -> bool {
    let wave = 0.5 + 0.5 * ((age / BREATH) * std::f32::consts::TAU).cos();
    let alpha = if age < BREATH_FOR { LOW + (1.0 - LOW) * wave } else { 1.0 };
    p.rect_stroke(hole, 0.0, Stroke::new(2.0, tok::ACCENT.gamma_multiply(alpha)), StrokeKind::Outside);
    age < BREATH_FOR
}

/// A small filled triangle from the edge of the card towards the element, at the height of the element.
fn arrow(p: &mut Painter, side: Side, card: Rect, spot: Rect) {
    if !card.is_positive() {
        return;
    }
    let (a, b, c) = match side {
        Side::Inside => return,
        Side::Left => {
            let y = between(spot.center().y, card.min.y + ARROW, card.max.y - ARROW);
            (Pos2::new(card.max.x, y - ARROW), Pos2::new(card.max.x, y + ARROW), Pos2::new(card.max.x + ARROW, y))
        }
        Side::Right => {
            let y = between(spot.center().y, card.min.y + ARROW, card.max.y - ARROW);
            (Pos2::new(card.min.x, y - ARROW), Pos2::new(card.min.x, y + ARROW), Pos2::new(card.min.x - ARROW, y))
        }
        Side::Above => {
            let x = between(spot.center().x, card.min.x + ARROW, card.max.x - ARROW);
            (Pos2::new(x - ARROW, card.max.y), Pos2::new(x + ARROW, card.max.y), Pos2::new(x, card.max.y + ARROW))
        }
        Side::Below => {
            let x = between(spot.center().x, card.min.x + ARROW, card.max.x - ARROW);
            (Pos2::new(x - ARROW, card.min.y), Pos2::new(x + ARROW, card.min.y), Pos2::new(x, card.min.y - ARROW))
        }
    };
    p.add(Shape::convex_polygon(vec![a, b, c], tok::ACCENT, Stroke::NONE));
}

/// True when the user pressed on the element itself and not on the card. Not for `Spot::Picture`, where
/// dragging is the point.
fn pressed(ctx: &egui::Context, spot: Option<Spot>, rect: Rect, card: Rect) -> bool {
    if spot.is_none_or(|s| s == Spot::Picture) {
        return false;
    }
    ctx.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p) && !card.contains(p)))
}

/// The action of the card: the last one that is not `Stay`.
fn last_of(act: Act, next: Act) -> Act {
    if next == Act::Stay { act } else { next }
}

/// The row above the title: the numbering and the small ×.
fn head(ui: &mut Ui, count: &str) -> Act {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    theme::text_at(ui, rect.left_center(), Align2::LEFT_CENTER, count, Type::Hud, tok::ACCENT_INK);
    let size = Vec2::splat(22.0);
    let cross = Rect::from_min_size(Pos2::new(rect.max.x - size.x, rect.min.y), size);
    let resp = ui.interact(cross, ui.scope_id().with("close"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close this tutorial"));
    theme::draw_icon(ui, cross, Icon::Close, if resp.hovered() { tok::INK_STRONG } else { tok::MUTED });
    if resp.on_hover_text("Close this tutorial").on_hover_cursor(CursorIcon::PointingHand).clicked() { Act::Close } else { Act::Stay }
}

/// The title and the wrapped text of the step.
fn title(ui: &mut Ui, step: &Step) {
    theme::label(ui, step.title, Type::Display(18), tok::INK_STRONG);
    ui.add_space(6.0);
    ui.add(egui::Label::new(egui::RichText::new(step.text).font(Type::Body.font()).color(tok::INK)).wrap());
}

/// BACK (not on the first step) and NEXT, or GOT IT on the last step, at the right.
fn feet(ui: &mut Ui, first: bool, last: bool) -> Act {
    let mut act = Act::Stay;
    ui.horizontal(|ui| {
        if !first && theme::button(ui, "BACK", false, true, 0.0).clicked() {
            act = Act::Back;
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if theme::button(ui, if last { "GOT IT" } else { "NEXT" }, true, true, 0.0).clicked() {
                act = if last { Act::Close } else { Act::Next };
            }
        });
    });
    act
}

/// The clickable text below the buttons, underlined when it is hovered.
fn never(ui: &mut Ui) -> Act {
    let size = theme::text_size(ui, NEVER, Type::Body);
    let (rect, _) = ui.allocate_exact_size(size + Vec2::new(8.0, 6.0), Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with("never"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, NEVER));
    let mut job = theme::job(NEVER, Type::Body, if resp.hovered() { tok::INK } else { tok::MUTED });
    if resp.hovered() {
        job.sections[0].format.underline = Stroke::new(1.0, tok::MUTED);
    }
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(rect.min, galley, Color32::WHITE);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() { Act::Never } else { Act::Stay }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TOUR: Tour = Tour {
        id: "test",
        steps: &[
            Step { spot: Some(Spot::Open), title: "One", text: "First." },
            Step { spot: None, title: "Two", text: "Second." },
            Step { spot: Some(Spot::Layers), title: "Three", text: "Third." },
        ],
    };
    const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1000.0, y: 800.0 } };
    const CARD: Vec2 = Vec2 { x: 320.0, y: 140.0 };

    /// One frame with the elements at `marks`.
    fn frame(ctx: &egui::Context, guide: &mut Guide, marks: &[(Spot, Rect)], events: Vec<egui::Event>) -> Option<Event> {
        let input = egui::RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
        let mut event = None;
        ctx.run_ui(input, |ui| {
            guide.begin_frame();
            marks.iter().for_each(|(s, r)| guide.mark(*s, *r));
            event = event.or(guide.show(ui.ctx()));
        })
        .drop_without_applying_deltas();
        event
    }

    fn key(key: Key) -> Vec<egui::Event> {
        vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
    }

    fn start() -> (egui::Context, Guide) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut guide = Guide::default();
        guide.start(&TOUR);
        (ctx, guide)
    }

    fn marks() -> [(Spot, Rect); 2] {
        let at = |x: f32| Rect::from_min_size(Pos2::new(x, 100.0), Vec2::splat(40.0));
        [(Spot::Open, at(100.0)), (Spot::Layers, at(300.0))]
    }

    #[test]
    fn the_card_finds_a_side() {
        let at = |a: [f32; 2], b: [f32; 2]| place(SCREEN, Rect::from_min_max(a.into(), b.into()), CARD);
        assert_eq!(at([100.0, 300.0], [200.0, 340.0]), (Pos2::new(214.0, 250.0), Side::Right));
        assert_eq!(at([0.0, 0.0], [60.0, 60.0]), (Pos2::new(74.0, 12.0), Side::Right), "pushed into the screen");
        assert_eq!(at([800.0, 100.0], [900.0, 140.0]).1, Side::Below);
        assert_eq!(at([900.0, 700.0], [990.0, 740.0]), (Pos2::new(566.0, 648.0), Side::Left));
        assert_eq!(at([100.0, 700.0], [800.0, 740.0]).1, Side::Above);
        assert_eq!(at([0.0, 0.0], [1000.0, 800.0]).1, Side::Inside);
    }

    #[test]
    fn the_keys_lead_through_all_steps() {
        let (ctx, mut guide) = start();
        for step in 0..3 {
            assert_eq!(guide.index, step);
            assert_eq!(frame(&ctx, &mut guide, &marks(), vec![]), None);
            let end = frame(&ctx, &mut guide, &marks(), key(Key::Enter));
            assert_eq!(end, (step == 2).then_some(Event::Done("test")));
        }
        assert!(guide.running().is_none());
        guide.start(&TOUR);
        assert_eq!(frame(&ctx, &mut guide, &marks(), key(Key::Escape)), Some(Event::Done("test")));
        guide.start(&TOUR);
        guide.stop();
        assert!(frame(&ctx, &mut guide, &marks(), vec![]).is_none() && guide.running().is_none());
    }

    #[test]
    fn missing_elements_are_skipped_but_not_at_once() {
        let (ctx, mut guide) = start();
        let only = [marks()[1]];
        (1..WAIT).for_each(|_| assert!(frame(&ctx, &mut guide, &only, vec![]).is_none() && guide.index == 0));
        frame(&ctx, &mut guide, &only, vec![]);
        assert_eq!(guide.index, 1);
        frame(&ctx, &mut guide, &[], key(Key::Enter));
        let end = (0..2 * WAIT).find_map(|_| frame(&ctx, &mut guide, &[], vec![]));
        assert_eq!(end, Some(Event::Done("test")));
    }

    #[test]
    fn a_click_on_the_element_goes_on() {
        let (ctx, mut guide) = start();
        let pos = Pos2::new(120.0, 120.0);
        let press = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        frame(&ctx, &mut guide, &marks(), vec![]);
        frame(&ctx, &mut guide, &marks(), vec![egui::Event::PointerMoved(pos), press]);
        assert_eq!(guide.index, 1);
    }
}
