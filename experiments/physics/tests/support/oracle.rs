//! Independent numerical references for the two bounded test families.

/// Invert the constitutive relation by bisection, then add one lossless
/// interface at a time. Internal round trips add as incoherent powers.
pub fn reflection(loading: f64, interfaces: u16) -> f64 {
    assert!((0.0..=0.05).contains(&loading));
    let (mut lo, mut hi) = (0.0, 2.0 * loading);
    for _ in 0..54 {
        let d = (lo + hi) / 2.0;
        let y = d * (2.0 + d);
        if y / (y + 3.0) < loading {
            lo = d;
        } else {
            hi = d;
        }
    }
    let d = (lo + hi) / 2.0;
    let face = (d / (2.0 + d)).powi(2);
    let mut reflected = 0.0;
    for _ in 0..interfaces {
        let through = 1.0 - reflected;
        // Two traversals of the stack and a geometric sum of return paths.
        reflected += through * face * through / (1.0 - face * reflected);
    }
    reflected
}

pub fn optical(loading: f64, interfaces: u16) -> f64 {
    1.0 - reflection(loading, interfaces)
}

/// Classical fourth-order Runge–Kutta over 32 substeps per unit contact.
pub fn cooling(ntu: f64, contacts: u16) -> f64 {
    assert!((0.0..=0.05).contains(&ntu) && (1..=128).contains(&contacts));
    let mut theta = 1.0;
    let step = |value| -ntu * value / 32.0;
    for _ in 0..32 * contacts {
        let k1 = step(theta);
        let k2 = step(theta + k1 / 2.0);
        let k3 = step(theta + k2 / 2.0);
        let k4 = step(theta + k3);
        theta += (k1 + 2.0 * (k2 + k3) + k4) / 6.0;
    }
    theta
}
