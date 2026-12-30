//! A picture described as shapes and text, plus the parts of it that can be clicked.
//!
//! Views are built here without touching Windows, so they can be tested anywhere.
//! All sizes are in pixels at 100% scaling.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn area(x: f32, y: f32, w: f32, h: f32) -> Area {
    Area { x, y, w, h }
}

impl Area {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn inset(&self, by: f32) -> Area {
        area(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }
}

/// Colours by purpose; each theme gives them values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Surface,
    Sunken,
    Line,
    Outline,
    Hover,
    Selected,
    Text,
    Muted,
    Accent,
    OnAccent,
}

impl Tone {
    /// As 0xRRGGBB.
    pub fn color(self, dark: bool) -> u32 {
        let (light_value, dark_value) = match self {
            Tone::Surface => (0xFF_FFFF, 0x1F_1F1F),
            Tone::Sunken => (0xF4_F4F4, 0x18_1818),
            Tone::Line => (0xEA_EAEA, 0x2E_2E2E),
            Tone::Outline => (0xD4_D4D4, 0x41_4141),
            Tone::Hover => (0xF2_F2F2, 0x2A_2A2A),
            Tone::Selected => (0xE6_E6E6, 0x38_3838),
            Tone::Text => (0x1A_1A1A, 0xEC_ECEC),
            Tone::Muted => (0x66_6666, 0x9C_9C9C),
            Tone::Accent => (0x25_63EB, 0x4C_8DFF),
            Tone::OnAccent => (0xFF_FFFF, 0xFF_FFFF),
        };
        if dark {
            dark_value
        } else {
            light_value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Font {
    Small,
    Body,
    Strong,
    Title,
    Icon,
}

impl Font {
    /// Height and weight.
    pub fn metrics(self) -> (f32, i32) {
        match self {
            Font::Small => (12.0, 400),
            Font::Body => (13.0, 400),
            Font::Strong => (13.0, 600),
            Font::Title => (18.0, 600),
            Font::Icon => (12.0, 400),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Box { area: Area, radius: f32, fill: Option<Tone>, outline: Option<Tone> },
    Text { area: Area, text: String, font: Font, tone: Tone, align: Align },
}

/// Something that responds to the mouse and keyboard.
#[derive(Clone, Debug, PartialEq)]
pub struct Target<A> {
    pub area: Area,
    pub action: A,
}

#[derive(Clone, Debug)]
pub struct Scene<A> {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<Shape>,
    pub targets: Vec<Target<A>>,
}

impl<A: Clone + PartialEq> Scene<A> {
    pub fn new(width: f32) -> Self {
        Scene { width, height: 0.0, shapes: Vec::new(), targets: Vec::new() }
    }

    pub fn fill(&mut self, area: Area, radius: f32, tone: Tone) {
        self.shapes.push(Shape::Box { area, radius, fill: Some(tone), outline: None });
    }

    pub fn card(&mut self, area: Area, radius: f32, fill: Tone, outline: Tone) {
        self.shapes.push(Shape::Box { area, radius, fill: Some(fill), outline: Some(outline) });
    }

    pub fn text(&mut self, area: Area, text: impl Into<String>, font: Font, tone: Tone, align: Align) {
        self.shapes.push(Shape::Text { area, text: text.into(), font, tone, align });
    }

    pub fn target(&mut self, area: Area, action: A) {
        self.targets.push(Target { area, action });
    }

    /// The topmost target at a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<&A> {
        self.targets.iter().rev().find(|t| t.area.contains(x, y)).map(|t| &t.action)
    }

    pub fn area_of(&self, action: &A) -> Option<Area> {
        self.targets.iter().find(|t| t.action == *action).map(|t| t.area)
    }
}
