//! Declared independent synthetic apparatus; learner receives observations only.
use crate::math::Point;
pub const FIXTURES: [&str; 8] = [
    "acoustic_v1",
    "code_v1",
    "gesture_v1",
    "code_cross_negative",
    "gesture_cross_mixed",
    "acoustic_cross_negative",
    "acoustic_v2",
    "out_of_family",
];
pub fn observe(fixture: &str, (x, y): Point) -> i64 {
    let (a, b, c, offset) = match fixture {
        "acoustic_v1" | "code_v1" | "gesture_v1" => (1, 1, 0, 0),
        "code_cross_negative" => (16, 1, -1, 0),
        "gesture_cross_mixed" => (9, 16, 1, 0),
        "acoustic_cross_negative" => (1, 9, -1, 0),
        "acoustic_v2" => (4, 9, 1, 0),
        "out_of_family" => (1, 1, 0, 17),
        _ => panic!("only declared synthetic fixtures"),
    };
    a * x * x + b * y * y + c * x * y + offset
}
