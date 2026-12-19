#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Fast,
    Human,
}

impl Pace {
    pub fn parse(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("human") {
            Self::Human
        } else {
            Self::Fast
        }
    }

    pub fn click_hold_ms(self) -> u64 {
        match self {
            Self::Fast => 35,
            Self::Human => 80,
        }
    }

    pub fn key_hold_ms(self) -> u64 {
        match self {
            Self::Fast => 15,
            Self::Human => 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedPoint {
    pub x: f32,
    pub y: f32,
    pub t_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyEvent {
    pub ch: char,
    pub down_ms: u32,
    pub hold_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollStep {
    pub delta: i32,
    pub delay_ms: u32,
}
