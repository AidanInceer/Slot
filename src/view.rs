//! What the pill and the settings window look like, and what can be clicked in them.

use crate::config::{Config, Layout, Others, Rule, When};
use crate::kinds::Kind;
use crate::scene::{area, Align, Area, Font, Scene, Tone};
use crate::zones::MAX_COLUMNS;

pub mod icon {
    //! Characters in the Segoe MDL2 Assets font.
    pub const SETTINGS: &str = "\u{E9E9}";
    pub const CLOSE: &str = "\u{E711}";
    pub const UP: &str = "\u{E74A}";
    pub const MINUS: &str = "\u{E738}";
    pub const PLUS: &str = "\u{E710}";
    pub const BACK: &str = "\u{E72B}";
    pub const DOWN: &str = "\u{E70D}";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Pick(usize),
    Settings,
    Divider(usize),
    Key,
    FewerSections,
    MoreSections,
    Section(usize, usize),
    When(usize),
    Forward(usize),
    Remove(usize),
    Others,
    /// Puts a program that is not in this layout into a section.
    Adopt(usize, usize),
    /// Chooses a kind's section; 0 means minimise.
    Kind(Kind, usize),
    Suggestion(usize),
    NewLayout,
    DeleteLayout,
    General,
    Back,
    Startup,
    /// By position in `Config::hotkeys`.
    Hotkey(usize),
    KeepPill,
    Monitor,
    Gap,
    AutoUpdate,
    CheckForUpdates,
    CopyIssues,
    ClearIssues,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Layout,
    General,
}

/// Most programs shown that are not in the layout.
pub const MAX_LEFT_OUT: usize = 6;

/// Everything the settings window shows.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub config: Config,
    pub selected: usize,
    pub page: Page,
    pub hover: Option<Action>,
    /// The item reached with the Tab key.
    pub focus: Option<Action>,
    /// Waiting for a key press for this item.
    pub recording: Option<Action>,
    /// Names of programs that are open, or in other layouts, but not in this one.
    pub left_out: Vec<(String, Kind)>,
    /// The version, and how the last check for a new one went.
    pub version: String,
    pub suggestions: Vec<String>,
    pub highlighted: usize,
    pub message: Option<String>,
    pub start_with_windows: bool,
    pub monitor: String,
    pub issues: Vec<String>,
}

impl Model {
    pub fn layout(&self) -> &Layout {
        &self.config.layouts[self.selected.min(self.config.layouts.len() - 1)]
    }

    pub fn layout_mut(&mut self) -> &mut Layout {
        let last = self.config.layouts.len() - 1;
        &mut self.config.layouts[self.selected.min(last)]
    }
}

pub struct SettingsView {
    pub scene: Scene<Action>,
    /// Where the two real text boxes go, on the page that has them.
    pub name_box: Option<Area>,
    pub add_box: Option<Area>,
    pub screen: Area,
}

/// Measures text, so that the pill can hug its labels.
pub type Measure<'a> = &'a dyn Fn(&str, Font) -> f32;

// ---------------------------------------------------------------------- pill

const PILL_HEIGHT: f32 = 36.0;
const PILL_ITEM: f32 = 28.0;
const PILL_EDGE: f32 = 4.0;

struct PillState<'a> {
    selected: Option<usize>,
    hover: Option<&'a Action>,
    focus: Option<&'a Action>,
    settings: bool,
}

fn pill_width(config: &Config, settings: bool, measure: Measure) -> f32 {
    let labels: f32 = config.layouts.iter().map(|layout| pill_item_width(layout, measure)).sum();
    let gaps = 2.0 * config.layouts.len().saturating_sub(usize::from(!settings)) as f32;
    2.0 * PILL_EDGE + labels + gaps + if settings { PILL_ITEM } else { 0.0 }
}

fn pill_item_width(layout: &Layout, measure: Measure) -> f32 {
    12.0 + measure(&layout.name, Font::Strong).ceil() + 6.0 + key_width(layout, measure) + 12.0
}

fn key_width(layout: &Layout, measure: Measure) -> f32 {
    measure(&layout.key.to_string(), Font::Small).ceil()
}

fn draw_pill(
    scene: &mut Scene<Action>,
    x: f32,
    y: f32,
    config: &Config,
    state: &PillState,
    measure: Measure,
) {
    let whole = area(x, y, pill_width(config, state.settings, measure), PILL_HEIGHT);
    scene.card(whole, PILL_HEIGHT / 2.0, Tone::Surface, Tone::Outline);
    let mut left = x + PILL_EDGE;
    let top = y + PILL_EDGE;
    for (i, layout) in config.layouts.iter().enumerate() {
        let action = Action::Pick(i);
        let item = area(left, top, pill_item_width(layout, measure), PILL_ITEM);
        let selected = state.selected == Some(i);
        if selected {
            scene.fill(item, PILL_ITEM / 2.0, Tone::Selected);
        } else if state.hover == Some(&action) {
            scene.fill(item, PILL_ITEM / 2.0, Tone::Hover);
        }
        let key = key_width(layout, measure);
        let name = area(item.x + 12.0, top, item.w - 30.0 - key, PILL_ITEM);
        let (font, tone) = if selected { (Font::Strong, Tone::Text) } else { (Font::Body, Tone::Muted) };
        scene.text(name, &layout.name, font, tone, Align::Center);
        let key_area = area(item.right() - 12.0 - key, top, key + 1.0, PILL_ITEM);
        scene.text(key_area, layout.key.to_string(), Font::Small, Tone::Muted, Align::Left);
        focus_ring(scene, item, PILL_ITEM / 2.0, state.focus == Some(&action));
        scene.target(item, action);
        left += item.w + 2.0;
    }
    if state.settings {
        let item = area(left, top, PILL_ITEM, PILL_ITEM);
        if state.hover == Some(&Action::Settings) {
            scene.fill(item, PILL_ITEM / 2.0, Tone::Hover);
        }
        scene.text(item, icon::SETTINGS, Font::Icon, Tone::Muted, Align::Center);
        focus_ring(scene, item, PILL_ITEM / 2.0, state.focus == Some(&Action::Settings));
        scene.target(item, Action::Settings);
    }
}

/// The floating pill on its own.
pub fn pill(
    config: &Config,
    active: Option<usize>,
    hover: Option<&Action>,
    measure: Measure,
) -> Scene<Action> {
    let mut scene = Scene::new(pill_width(config, true, measure));
    scene.height = PILL_HEIGHT;
    let state = PillState { selected: active, hover, focus: None, settings: true };
    draw_pill(&mut scene, 0.0, 0.0, config, &state, measure);
    scene
}

// ------------------------------------------------------------------ settings

pub const WIDTH: f32 = 560.0;
const EDGE: f32 = 24.0;
const INNER: f32 = WIDTH - 2.0 * EDGE;
const ROW: f32 = 40.0;
const KIND_ROW: f32 = 32.0;
const SMALL_BUTTON: f32 = 24.0;
// Columns of the program list.
const SECTION_X: f32 = 236.0;
const WHEN_X: f32 = 356.0;
const WHEN_W: f32 = 120.0;

pub fn when_label(when: When) -> &'static str {
    match when {
        When::Open => "Open it",
        When::PlaceIfOpen => "Place if open",
        When::Minimise => "Minimise",
    }
}

pub fn others_label(others: Others) -> &'static str {
    match others {
        Others::LeaveAlone => "Leave alone",
        Others::Minimise => "Minimise",
        Others::SortByKind => "Sort by type",
    }
}

pub fn gap_label(gap: i32) -> String {
    if gap == 0 {
        "None".into()
    } else {
        format!("{gap} px")
    }
}

fn focus_ring(scene: &mut Scene<Action>, at: Area, radius: f32, focused: bool) {
    if focused {
        scene.shapes.push(crate::scene::Shape::Box {
            area: at,
            radius,
            fill: None,
            outline: Some(Tone::Accent),
        });
    }
}

struct Painter<'a> {
    scene: Scene<Action>,
    model: &'a Model,
    measure: Measure<'a>,
}

impl Painter<'_> {
    fn is_hot(&self, action: &Action) -> bool {
        self.model.hover.as_ref() == Some(action)
    }

    fn backing(&mut self, at: Area, action: &Action, selected: bool) {
        if selected {
            self.scene.fill(at, 6.0, Tone::Selected);
        } else if self.is_hot(action) {
            self.scene.fill(at, 6.0, Tone::Hover);
        }
        focus_ring(&mut self.scene, at, 6.0, self.model.focus.as_ref() == Some(action));
    }

    fn icon_button(&mut self, x: f32, y: f32, glyph: &str, action: Action) {
        let at = area(x, y, SMALL_BUTTON, SMALL_BUTTON);
        self.backing(at, &action, false);
        self.scene.text(at, glyph, Font::Icon, Tone::Muted, Align::Center);
        self.scene.target(at, action);
    }

    /// A quiet text button whose text, not its padding, lines up with `x`.
    fn link(&mut self, x: f32, y: f32, label: &str, action: Action) -> f32 {
        let width = (self.measure)(label, Font::Body).ceil() + 1.0;
        let at = area(x - 8.0, y, width + 16.0, 28.0);
        self.backing(at, &action, false);
        self.scene.text(area(x, y, width, 28.0), label, Font::Body, Tone::Muted, Align::Left);
        self.scene.target(at, action);
        width
    }

    /// Shows a value, and opens a menu when clicked.
    fn choice(&mut self, x: f32, y: f32, width: f32, label: &str, action: Action) {
        let at = area(x - 8.0, y, width + 8.0, 28.0);
        self.backing(at, &action, false);
        self.scene.text(area(x, y, width - 22.0, 28.0), label, Font::Body, Tone::Text, Align::Left);
        let arrow = area(x + width - 22.0, y, 18.0, 28.0);
        self.scene.text(arrow, icon::DOWN, Font::Icon, Tone::Muted, Align::Center);
        self.scene.target(at, action);
    }

    /// A key cap that waits for a key press once clicked.
    fn key_cap(&mut self, right: f32, y: f32, label: &str, action: Action) -> f32 {
        let recording = self.model.recording.as_ref() == Some(&action);
        let label = if recording { "Press keys" } else { label };
        let width = ((self.measure)(label, Font::Small).ceil() + 17.0).max(28.0);
        let at = area(right - width, y, width, SMALL_BUTTON);
        let fill = if self.is_hot(&action) { Tone::Hover } else { Tone::Surface };
        self.scene.card(at, 5.0, fill, if recording { Tone::Accent } else { Tone::Outline });
        focus_ring(&mut self.scene, at, 5.0, self.model.focus.as_ref() == Some(&action));
        self.scene.text(at, label, Font::Small, Tone::Text, Align::Center);
        self.scene.target(at, action);
        width
    }

    fn toggle(&mut self, right: f32, y: f32, on: bool, action: Action) {
        let at = area(right - 36.0, y, 36.0, 20.0);
        if on {
            self.scene.fill(at, 10.0, Tone::Accent);
            self.scene.fill(area(at.x + 19.0, y + 3.0, 14.0, 14.0), 7.0, Tone::OnAccent);
        } else {
            self.scene.card(at, 10.0, Tone::Sunken, Tone::Outline);
            self.scene.fill(area(at.x + 3.0, y + 3.0, 14.0, 14.0), 7.0, Tone::Muted);
        }
        focus_ring(&mut self.scene, at.inset(-3.0), 13.0, self.model.focus.as_ref() == Some(&action));
        self.scene.target(at, action);
    }

    fn rule_line(&mut self, y: f32) {
        self.scene.fill(area(EDGE, y, INNER, 1.0), 0.0, Tone::Line);
    }

    fn label(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str, tone: Tone) {
        self.scene.text(area(x, y, w, h), text, Font::Body, tone, Align::Left);
    }

    fn small(&mut self, x: f32, y: f32, w: f32, text: &str, align: Align) {
        self.scene.text(area(x, y, w, 24.0), text, Font::Small, Tone::Muted, align);
    }

    fn message(&mut self, y: f32) -> f32 {
        match &self.model.message {
            Some(message) => {
                let text = message.clone();
                self.label(EDGE, y, INNER, 28.0, &text, Tone::Accent);
                y + 28.0
            }
            None => y,
        }
    }
}

pub fn settings(model: &Model, measure: Measure) -> SettingsView {
    let painter = Painter { scene: Scene::new(WIDTH), model, measure };
    match model.page {
        Page::Layout => layout_page(painter),
        Page::General => general_page(painter),
    }
}

fn layout_page(mut p: Painter) -> SettingsView {
    let layout = p.model.layout().clone();
    let screen = area(EDGE, EDGE, INNER, INNER * 9.0 / 32.0);
    draw_screen(&mut p, screen, &layout);

    let mut y = screen.bottom() + 20.0;
    let cap = p.key_cap(WIDTH - EDGE, y + 2.0, &layout.key.to_string(), Action::Key);
    p.small(WIDTH - EDGE - cap - 48.0, y + 2.0, 40.0, "Key", Align::Right);
    let name_box = area(EDGE, y, INNER - 140.0, 28.0);

    y += 32.0;
    let widths: Vec<String> = layout.columns.iter().map(|w| format!("{}%", w.round())).collect();
    p.small(EDGE, y, 260.0, &widths.join("   /   "), Align::Left);
    let count = layout.columns.len();
    p.icon_button(WIDTH - EDGE - SMALL_BUTTON + 6.0, y, icon::PLUS, Action::MoreSections);
    p.icon_button(WIDTH - EDGE - 2.0 * SMALL_BUTTON + 4.0, y, icon::MINUS, Action::FewerSections);
    let sections = if count == 1 { "1 section".to_string() } else { format!("{count} sections") };
    p.small(WIDTH - EDGE - 2.0 * SMALL_BUTTON - 104.0, y, 100.0, &sections, Align::Right);

    y += 40.0;
    p.small(EDGE, y, 200.0, "Program, front one first", Align::Left);
    p.small(SECTION_X, y, 100.0, "Section", Align::Left);
    p.small(WHEN_X, y, WHEN_W, "When switching", Align::Left);
    y += 26.0;
    p.rule_line(y);
    for (i, rule) in layout.programs.iter().enumerate() {
        program_row(&mut p, y + 1.0, i, rule, count);
        y += ROW + 1.0;
        p.rule_line(y);
    }
    if !p.model.left_out.is_empty() {
        y += 16.0;
        p.small(EDGE, y, INNER, "Not in this layout yet. Pick a section to add one.", Align::Left);
        y += 26.0;
        p.rule_line(y);
        let left_out = p.model.left_out.clone();
        for (i, (name, kind)) in left_out.iter().take(MAX_LEFT_OUT).enumerate() {
            left_out_row(&mut p, y + 1.0, i, name, *kind, &layout);
            y += ROW + 1.0;
            p.rule_line(y);
        }
        y += 16.0;
        p.rule_line(y);
    }
    p.label(EDGE, y + 1.0, 200.0, ROW, "Everything else", Tone::Muted);
    p.choice(WHEN_X, y + 7.0, WHEN_W, others_label(layout.others), Action::Others);
    y += ROW + 1.0;
    p.rule_line(y);

    if layout.others == Others::SortByKind {
        for kind in Kind::ALL {
            kind_row(&mut p, y + 1.0, kind, &layout);
            y += KIND_ROW + 1.0;
        }
        p.rule_line(y);
    }

    let add_box = area(EDGE, y + 11.0, INNER, 20.0);
    y += ROW + 1.0;
    for (i, name) in p.model.suggestions.iter().enumerate() {
        let action = Action::Suggestion(i);
        let at = area(EDGE - 8.0, y, INNER + 16.0, 32.0);
        let chosen = i == p.model.highlighted;
        p.backing(at, &action, chosen);
        p.label(EDGE, y, INNER, 32.0, name, Tone::Text);
        p.scene.target(at, action);
        y += 32.0;
    }
    y = p.message(y);

    y += 12.0;
    let width = p.link(EDGE, y, "New layout", Action::NewLayout);
    if p.model.config.layouts.len() > 1 {
        p.link(EDGE + width + 24.0, y, "Delete this layout", Action::DeleteLayout);
    }
    let width = (p.measure)("General", Font::Body).ceil() + 1.0;
    p.link(WIDTH - EDGE - width, y, "General", Action::General);
    p.scene.height = y + 28.0 + 16.0;
    SettingsView { scene: p.scene, name_box: Some(name_box), add_box: Some(add_box), screen }
}

/// A small copy of the monitor, with this layout's programs in place.
fn draw_screen(p: &mut Painter, screen: Area, layout: &Layout) {
    const TITLE: f32 = 20.0;
    p.scene.card(screen, 8.0, Tone::Sunken, Tone::Outline);
    let total: f64 = layout.columns.iter().sum();
    let mut edges = vec![screen.x];
    let mut done = 0.0;
    for column in &layout.columns {
        done += column;
        edges.push(screen.x + (f64::from(screen.w) * done / total) as f32);
    }
    let hovered = match p.model.hover {
        Some(Action::Section(i, _) | Action::When(i) | Action::Forward(i) | Action::Remove(i)) => Some(i),
        _ => None,
    };
    for (section, span) in edges.windows(2).enumerate() {
        let stack: Vec<(usize, &Rule)> = layout
            .programs
            .iter()
            .enumerate()
            .filter(|(_, rule)| rule.section == section + 1 && rule.when != When::Minimise)
            .take(5)
            .collect();
        // Back to front, so that each title bar stays visible.
        for (depth, (i, rule)) in stack.iter().rev().enumerate() {
            let top = screen.y + 5.0 + depth as f32 * TITLE;
            let window = area(span[0] + 5.0, top, span[1] - span[0] - 10.0, screen.bottom() - 5.0 - top);
            let outline = if hovered == Some(*i) { Tone::Accent } else { Tone::Outline };
            p.scene.card(window, 5.0, Tone::Surface, outline);
            let title = area(window.x + 8.0, window.y, window.w - 16.0, TITLE);
            p.scene.text(title, &rule.name, Font::Small, Tone::Text, Align::Left);
        }
    }
    for (i, &x) in edges[1..edges.len() - 1].iter().enumerate() {
        let action = Action::Divider(i);
        let hot = p.is_hot(&action) || p.model.focus.as_ref() == Some(&action);
        let (width, tone) = if hot { (3.0, Tone::Accent) } else { (1.0, Tone::Outline) };
        p.scene.fill(area(x - width / 2.0, screen.y + 1.0, width, screen.h - 2.0), 0.0, tone);
        p.scene.target(area(x - 5.0, screen.y, 10.0, screen.h), action);
    }
    let state = PillState {
        selected: Some(p.model.selected),
        hover: p.model.hover.as_ref(),
        focus: p.model.focus.as_ref(),
        settings: false,
    };
    let width = pill_width(&p.model.config, false, p.measure);
    let x = (screen.x + (screen.w - width) / 2.0).round();
    draw_pill(&mut p.scene, x, screen.bottom() - PILL_HEIGHT - 12.0, &p.model.config, &state, p.measure);
}

/// Buttons for each section. Returns where the next button would go.
fn section_buttons(
    p: &mut Painter,
    y: f32,
    sections: usize,
    chosen: Option<usize>,
    action: impl Fn(usize) -> Action,
) -> f32 {
    let mut x = SECTION_X - 8.0;
    for section in 1..=sections.min(MAX_COLUMNS) {
        section_button(p, x, y, &section.to_string(), chosen == Some(section), action(section));
        x += 26.0;
    }
    x
}

fn section_button(p: &mut Painter, x: f32, y: f32, label: &str, chosen: bool, action: Action) {
    let at = area(x, y, SMALL_BUTTON, SMALL_BUTTON);
    p.backing(at, &action, chosen);
    let (font, tone) = if chosen { (Font::Strong, Tone::Text) } else { (Font::Body, Tone::Muted) };
    p.scene.text(at, label, font, tone, Align::Center);
    p.scene.target(at, action);
}

fn left_out_row(p: &mut Painter, y: f32, i: usize, name: &str, kind: Kind, layout: &Layout) {
    p.label(EDGE, y, SECTION_X - EDGE - 12.0, ROW, name, Tone::Muted);
    let button_y = y + (ROW - SMALL_BUTTON) / 2.0;
    section_buttons(p, button_y, layout.columns.len(), None, |section| Action::Adopt(i, section));
    let now = match layout.others {
        Others::LeaveAlone => "Left alone for now".to_string(),
        Others::Minimise => "Minimised for now".to_string(),
        Others::SortByKind => match layout.section_for_kind(kind) {
            Some(section) => format!("In {section}, by type"),
            None => "Minimised, by type".to_string(),
        },
    };
    p.label(WHEN_X, y, WHEN_W + 40.0, ROW, &now, Tone::Muted);
}

fn kind_row(p: &mut Painter, y: f32, kind: Kind, layout: &Layout) {
    p.label(EDGE + 16.0, y, SECTION_X - EDGE - 28.0, KIND_ROW, kind.label(), Tone::Muted);
    let chosen = layout.section_for_kind(kind);
    let button_y = y + (KIND_ROW - SMALL_BUTTON) / 2.0;
    let x = section_buttons(p, button_y, layout.columns.len(), chosen, |section| Action::Kind(kind, section));
    section_button(p, x, button_y, "\u{2013}", chosen.is_none(), Action::Kind(kind, 0));
    if chosen.is_none() {
        p.label(WHEN_X, y, WHEN_W, KIND_ROW, "Minimise", Tone::Muted);
    }
}

fn program_row(p: &mut Painter, y: f32, i: usize, rule: &Rule, sections: usize) {
    p.label(EDGE, y, SECTION_X - EDGE - 12.0, ROW, &rule.name, Tone::Text);
    let button_y = y + (ROW - SMALL_BUTTON) / 2.0;
    if rule.when != When::Minimise {
        section_buttons(p, button_y, sections, Some(rule.section), |section| Action::Section(i, section));
    }
    p.choice(WHEN_X, y + 6.0, WHEN_W, when_label(rule.when), Action::When(i));
    let right = WIDTH - EDGE - SMALL_BUTTON + 6.0;
    if i > 0 {
        p.icon_button(right - SMALL_BUTTON - 2.0, button_y, icon::UP, Action::Forward(i));
    }
    p.icon_button(right, button_y, icon::CLOSE, Action::Remove(i));
}

fn general_page(mut p: Painter) -> SettingsView {
    const ROW: f32 = 48.0;
    const VALUE_W: f32 = 200.0;
    let right = WIDTH - EDGE;
    let mut y = 20.0;
    p.icon_button(EDGE - 6.0, y + 2.0, icon::BACK, Action::Back);
    p.scene.text(area(EDGE + 28.0, y, 300.0, 28.0), "General", Font::Title, Tone::Text, Align::Left);
    y += 44.0;
    p.rule_line(y);
    let hotkeys = p.model.config.hotkeys().map(|(label, keys)| (label, keys.replace('+', " + ")));
    for (i, (label, keys)) in hotkeys.into_iter().take(3).enumerate() {
        p.label(EDGE, y + 1.0, 300.0, ROW, label, Tone::Text);
        p.key_cap(right, y + 13.0, &keys, Action::Hotkey(i));
        y += ROW + 1.0;
        p.rule_line(y);
    }
    for (i, label) in [
        "Start with Windows",
        "Update automatically",
        "Keep the pill on screen",
        "Monitor",
        "Gap between windows",
    ]
    .into_iter()
    .enumerate()
    {
        let choice_y = y + 1.0 + (ROW - 28.0) / 2.0;
        p.label(EDGE, y + 1.0, 240.0, ROW, label, Tone::Text);
        match i {
            0 => p.toggle(right, y + 15.0, p.model.start_with_windows, Action::Startup),
            1 => p.toggle(right, y + 15.0, p.model.config.auto_update, Action::AutoUpdate),
            2 => p.toggle(right, y + 15.0, p.model.config.keep_pill_visible, Action::KeepPill),
            3 => {
                let monitor = p.model.monitor.clone();
                p.choice(right - VALUE_W, choice_y, VALUE_W, &monitor, Action::Monitor);
            }
            _ => {
                let gap = gap_label(p.model.config.gap);
                p.choice(right - VALUE_W, choice_y, VALUE_W, &gap, Action::Gap);
            }
        }
        y += ROW + 1.0;
        p.rule_line(y);
    }
    y = p.message(y + 4.0);
    y += 16.0;
    p.scene.text(area(EDGE, y, 200.0, 24.0), "Issues", Font::Strong, Tone::Text, Align::Left);
    if p.model.issues.is_empty() {
        p.small(EDGE, y + 24.0, INNER, "None so far.", Align::Left);
        y += 48.0;
    } else {
        let clear = (p.measure)("Clear", Font::Body).ceil() + 1.0;
        let copy = (p.measure)("Copy", Font::Body).ceil() + 1.0;
        p.link(right - clear, y - 2.0, "Clear", Action::ClearIssues);
        p.link(right - clear - 24.0 - copy, y - 2.0, "Copy", Action::CopyIssues);
        y += 26.0;
        for line in p.model.issues.iter().take(6) {
            p.small(EDGE, y, INNER, line, Align::Left);
            y += 22.0;
        }
    }
    y += 12.0;
    let version = p.model.version.clone();
    p.small(EDGE, y + 2.0, 340.0, &version, Align::Left);
    let width = (p.measure)("Check for updates", Font::Body).ceil() + 1.0;
    p.link(right - width, y, "Check for updates", Action::CheckForUpdates);
    p.scene.height = y + 28.0 + 16.0;
    SettingsView { scene: p.scene, name_box: None, add_box: None, screen: Area::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(text: &str, font: Font) -> f32 {
        text.chars().count() as f32 * font.metrics().0 * 0.55
    }

    fn assert_tidy(scene: &Scene<Action>) {
        for t in &scene.targets {
            assert!(t.area.x >= 0.0 && t.area.right() <= scene.width, "{t:?} is cut off");
            assert!(t.area.y >= 0.0 && t.area.bottom() <= scene.height, "{t:?} is cut off");
        }
        for (i, a) in scene.targets.iter().enumerate() {
            for b in &scene.targets[i + 1..] {
                assert_ne!(a.action, b.action, "two targets do the same thing");
                let apart = a.area.right() <= b.area.x + 0.01
                    || b.area.right() <= a.area.x + 0.01
                    || a.area.bottom() <= b.area.y + 0.01
                    || b.area.bottom() <= a.area.y + 0.01;
                let on_screen = matches!(a.action, Action::Divider(_));
                assert!(apart || on_screen, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn everything_fits_and_nothing_overlaps() {
        let mut model = Model {
            suggestions: vec!["Notepad".into(), "Slack".into()],
            left_out: vec![("Spotify".into(), Kind::Music); 9],
            version: "Slot 0.2.7".into(),
            ..Model::default()
        };
        for layout in &mut model.config.layouts {
            layout.others = Others::SortByKind;
        }
        for selected in 0..3 {
            model.selected = selected;
            assert_tidy(&settings(&model, &measure).scene);
        }
        model.page = Page::General;
        model.issues = vec!["Something went wrong".into(); 9];
        assert_tidy(&settings(&model, &measure).scene);
        assert_tidy(&pill(&model.config, Some(1), None, &measure));
    }

    #[test]
    fn clicking_the_pill_picks_a_layout() {
        let scene = pill(&Config::default(), None, None, &measure);
        let at = scene.area_of(&Action::Pick(1)).unwrap();
        assert_eq!(scene.hit(at.x + 5.0, at.y + 5.0), Some(&Action::Pick(1)));
        assert_eq!(scene.hit(at.x + 5.0, -3.0), None);
    }

    #[test]
    fn left_out_programs_can_be_placed() {
        let model =
            Model { left_out: vec![("Spotify".into(), Kind::Music)], selected: 1, ..Model::default() };
        let scene = settings(&model, &measure).scene;
        assert!(scene.area_of(&Action::Adopt(0, 2)).is_some());
        assert!(scene.area_of(&Action::Adopt(0, 3)).is_none());
    }

    #[test]
    fn minimised_programs_have_no_section_to_choose() {
        let mut model = Model::default();
        model.layout_mut().programs[0].when = When::Minimise;
        let scene = settings(&model, &measure).scene;
        assert!(scene.area_of(&Action::Section(0, 1)).is_none());
        assert!(scene.area_of(&Action::Section(1, 1)).is_some());
    }
}
