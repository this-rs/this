#![cfg(feature = "listening")]
use this_audio_diagnostics::interaural_pcm16;
use this_voice::{
    Error, RATE,
    listening::{Emission, Scene},
};

fn room() -> Scene {
    Scene {
        size_m: [8., 9., 3.],
        walls: [0.; 6],
        air_celsius: 20.,
        ears_m: [[4.08, 4., 1.6], [3.92, 4., 1.6]],
    }
}
fn at(x: f64, y: f64) -> Emission {
    Emission {
        sample: 0,
        mouth_m: [x, y, 1.6],
        forward: [0., 1., 0.],
    }
}
fn packet() -> Vec<i16> {
    let mut x = vec![0; 6000];
    x[80] = 12000;
    x
}
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}
fn measure(pcm: &[[i16; 2]], ear: usize) -> (usize, f64) {
    (
        pcm.iter().position(|v| v[ear] != 0).unwrap(),
        pcm.iter().map(|x| f64::from(x[ear])).sum(),
    )
}
#[test]
fn impulse_recovers_distance_pressure_and_delay_in_air() {
    let mut scene = room();
    for temp in [-10., 0., 20., 40.] {
        scene.air_celsius = temp;
        let c = scene.speed_m_s().unwrap();
        assert!((c - 331.3 - 0.60 * temp).abs() < 1.1);
        for m in [at(4., 3.), at(4., 2.), at(5., 3.)] {
            let out = scene.receive(&packet(), &[m]).unwrap();
            for ear in 0..2 {
                let (sample, sum) = measure(&out, ear);
                let d = distance(m.mouth_m, scene.ears_m[ear]);
                let tau = d * 44100. / c;
                assert!(((sample - 80) as f64 - tau).abs() < 1.);
                assert!((sum * d / 12000. - 1.).abs() < 0.004, "{d} {sum}");
                assert!(out[out.len() - 64..].iter().all(|v| v[ear] == 0));
            }
        }
    }
}
#[test]
fn mirroring_the_source_swaps_ears_exactly() {
    let scene = room();
    let m = at(5.5, 3.8);
    let a = scene.receive(&packet(), &[m]).unwrap();
    let b = scene.receive(&packet(), &[at(2.5, 3.8)]).unwrap();
    assert!(a.iter().zip(&b).all(|(l, r)| l[0] == r[1] && l[1] == r[0]));
    let q = interaural_pcm16(RATE, &a).unwrap();
    let d = distance(m.mouth_m, scene.ears_m[1]) - distance(m.mouth_m, scene.ears_m[0]);
    assert!(q.correlation > 0.5 && !q.at_limit);
    assert!((q.right_delay_samples - d * 44100. / scene.speed_m_s().unwrap()).abs() < 2.);
    assert!(q.right_minus_left_db < -3.);
    let front = scene.receive(&packet(), &[at(4., 2.)]).unwrap();
    assert!(front.iter().all(|x| x[0] == x[1]));
}
#[test]
fn floor_return_is_causal_and_uses_the_mirrored_distance() {
    let mut scene = room();
    let m = at(4., 2.);
    let direct = scene.receive(&packet(), &[m]).unwrap();
    scene.walls[4] = 0.60;
    let wet = scene.receive(&packet(), &[m]).unwrap();
    let path = (2f64.powi(2) + 0.08f64.powi(2) + 3.2f64.powi(2)).sqrt();
    let delay = 80. + path * 44100. / scene.speed_m_s().unwrap();
    let j = wet.iter().zip(&direct).position(|(a, b)| a != b).unwrap();
    assert!((j as f64 - delay).abs() < 1.);
    assert_eq!(wet[..j], direct[..j]);
    let reflected = measure(&wet, 0).1 - measure(&direct, 0).1;
    assert!((reflected * path / 12000. - 0.6).abs() < 0.004);
    // A positive image alone does not preserve the speaker's axis.
    let up = Emission {
        forward: [0., 0., 1.],
        ..m
    };
    let down = Emission {
        forward: [0., 0., -1.],
        ..m
    };
    assert!(scene.paths(up).unwrap()[0][5].radiation < scene.paths(down).unwrap()[0][5].radiation);
}
#[test]
fn turning_away_at_fixed_distance_suppresses_upper_bands_more() {
    let scene = room();
    let m = at(4., 2.);
    let away = Emission {
        forward: [0., -1., 0.],
        ..m
    };
    let gain = |hz: f64| {
        let x = (0..8000)
            .map(|i| (9000. * (std::f64::consts::TAU * hz * f64::from(i) / 44100.).sin()) as i16)
            .collect::<Vec<_>>();
        let energy = |key| {
            scene
                .receive(&x, &[key])
                .unwrap()
                .iter()
                .map(|s| f64::from(s[0]).powi(2))
                .sum::<f64>()
        };
        10. * (energy(away) / energy(m)).log10()
    };
    assert!(gain(160.) > -0.5);
    assert!(gain(4800.) < -6.);
}
#[test]
fn same_motion_resolved_at_more_keys_preserves_continuity() {
    let mut scene = room();
    scene.walls = [0.35; 6];
    let x = (0..6000)
        .map(|n| ((n * 631) % 8192 - 4096) as i16)
        .collect::<Vec<_>>();
    let m = at(4., 2.);
    let fixed = scene.receive(&x, &[m]).unwrap();
    let keys = |step| {
        (0..6000u32)
            .step_by(step)
            // A held last pose at a different instant is different motion.
            .chain(std::iter::once(5999))
            .map(|sample| Emission { sample, ..m })
            .collect::<Vec<_>>()
    };
    assert_eq!(fixed, scene.receive(&x, &keys(147)).unwrap());
    let motion = |step| {
        keys(step)
            .into_iter()
            .map(|mut p| {
                p.mouth_m[0] += f64::from(p.sample) / 44100.;
                p
            })
            .collect::<Vec<_>>()
    };
    let a = scene.receive(&x, &motion(147)).unwrap();
    let b = scene.receive(&x, &motion(49)).unwrap();
    let err = a
        .iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(&l, &r)| l.abs_diff(r))
        .max()
        .unwrap();
    assert!(err < 20, "{err}");
    assert_ne!(a, fixed);
}
#[test]
fn bad_clocks_coordinates_and_overload_are_errors() {
    let mut s = room();
    let x = packet();
    let m = at(4., 2.);
    for keys in [
        vec![],
        vec![m, m],
        vec![Emission { sample: 1, ..m }],
        vec![m, Emission { sample: 440, ..m }],
        vec![Emission {
            forward: [0.; 3],
            ..m
        }],
        vec![at(0., 2.)],
        vec![at(f64::NAN, 1.)],
    ] {
        assert!(s.receive(&x, &keys).is_err());
    }
    assert!(matches!(
        s.receive(&vec![30000; 6000], &[at(4., 3.6)]),
        Err(Error::Signal)
    ));
    s.walls[0] = 1.01;
    assert!(s.paths(m).is_err());
    s.walls = [0.; 6];
    s.ears_m[0] = s.ears_m[1];
    assert!(s.paths(m).is_err());
}

#[test]
fn bound_the_entire_path_and_arrival_record() {
    let s = room();
    let m = at(4., 2.);
    assert!(matches!(
        s.receive(&vec![0; RATE as usize * 60], &[m]),
        Err(Error::Clock)
    ));
    let start = at(4.02, 3.755);
    let end = Emission {
        sample: 441,
        ..at(4.14, 3.755)
    };
    assert!(s.paths(start).is_ok() && s.paths(end).is_ok());
    assert!(matches!(
        s.receive(&[0; 442], &[start, end]),
        Err(Error::Geometry)
    ));
}
