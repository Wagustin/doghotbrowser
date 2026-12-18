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
