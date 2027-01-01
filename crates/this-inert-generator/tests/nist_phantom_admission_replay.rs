//! Finite candidate-admission replay over immutable measured phantom ROI masks, not physical truth proof.
use this_inert_generator::resolve::{Limits, Query, Status, Theory, Verdict};
const NAMES: &[&str] = &[
    "T1a|NiCl2-1",
    "T1a|NiCl2-2",
    "T1a|NiCl2-3",
    "T1a|NiCl2-4",
    "T1a|NiCl2-5",
    "T2a|MnCl2-1",
    "T2a|MnCl2-2",
    "T2a|MnCl2-3",
    "T2a|MnCl2-4",
    "T2a|MnCl2-5",
    "T2a|MnCl2-6",
    "T2a|MnCl2-7",
    "T2a|MnCl2-8",
];
const ROWS: &[(u8, u16, u16)] = &[
    (5u8, 32u16, 32u16),
    (6u8, 64u16, 64u16),
    (7u8, 0u16, 0u16),
    (8u8, 256u16, 256u16),
    (9u8, 0u16, 0u16),
    (10u8, 0u16, 0u16),
    (11u8, 0u16, 0u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 129u16, 1u16),
    (1u8, 512u16, 0u16),
    (2u8, 4u16, 0u16),
    (3u8, 8u16, 8u16),
    (4u8, 0u16, 0u16),
    (5u8, 0u16, 0u16),
    (6u8, 0u16, 0u16),
    (7u8, 0u16, 0u16),
    (8u8, 0u16, 0u16),
    (9u8, 512u16, 512u16),
    (10u8, 1024u16, 0u16),
    (11u8, 0u16, 0u16),
    (12u8, 4096u16, 0u16),
    (0u8, 129u16, 1u16),
    (1u8, 0u16, 0u16),
    (2u8, 0u16, 0u16),
    (3u8, 8u16, 0u16),
    (4u8, 0u16, 0u16),
    (5u8, 32u16, 32u16),
    (6u8, 0u16, 0u16),
    (7u8, 128u16, 128u16),
    (8u8, 256u16, 256u16),
    (9u8, 512u16, 512u16),
    (10u8, 1024u16, 1024u16),
    (11u8, 2048u16, 2048u16),
    (12u8, 4096u16, 0u16),
    (0u8, 1u16, 1u16),
    (1u8, 0u16, 0u16),
    (2u8, 4u16, 4u16),
    (3u8, 8u16, 8u16),
    (4u8, 16u16, 16u16),
    (5u8, 32u16, 32u16),
    (6u8, 64u16, 64u16),
    (7u8, 128u16, 128u16),
    (8u8, 256u16, 0u16),
    (9u8, 514u16, 512u16),
    (10u8, 1024u16, 0u16),
    (11u8, 2048u16, 2048u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 1u16, 1u16),
    (1u8, 512u16, 0u16),
    (2u8, 4u16, 4u16),
    (3u8, 8u16, 8u16),
    (4u8, 16u16, 0u16),
    (5u8, 0u16, 0u16),
    (6u8, 64u16, 64u16),
    (7u8, 1u16, 0u16),
    (8u8, 0u16, 0u16),
    (9u8, 0u16, 0u16),
    (10u8, 1024u16, 0u16),
    (11u8, 2048u16, 2048u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 129u16, 1u16),
    (1u8, 512u16, 0u16),
    (2u8, 4u16, 4u16),
    (3u8, 8u16, 8u16),
    (4u8, 0u16, 0u16),
    (5u8, 32u16, 32u16),
    (6u8, 64u16, 64u16),
    (7u8, 129u16, 128u16),
    (8u8, 0u16, 0u16),
    (9u8, 0u16, 0u16),
    (10u8, 0u16, 0u16),
    (11u8, 0u16, 0u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 129u16, 0u16),
    (1u8, 2u16, 0u16),
    (2u8, 4u16, 4u16),
    (3u8, 8u16, 8u16),
    (4u8, 0u16, 0u16),
    (5u8, 32u16, 0u16),
    (6u8, 0u16, 0u16),
    (7u8, 0u16, 0u16),
    (8u8, 0u16, 0u16),
    (9u8, 512u16, 0u16),
    (10u8, 1024u16, 1024u16),
    (11u8, 2048u16, 0u16),
    (12u8, 4096u16, 0u16),
    (0u8, 0u16, 0u16),
    (1u8, 2u16, 0u16),
    (2u8, 0u16, 0u16),
    (3u8, 8u16, 8u16),
    (4u8, 16u16, 16u16),
    (5u8, 0u16, 0u16),
    (6u8, 0u16, 0u16),
    (7u8, 0u16, 0u16),
    (8u8, 0u16, 0u16),
    (9u8, 0u16, 0u16),
    (10u8, 1024u16, 1024u16),
    (11u8, 2048u16, 0u16),
    (12u8, 4096u16, 0u16),
    (0u8, 0u16, 0u16),
    (1u8, 0u16, 0u16),
    (2u8, 0u16, 0u16),
    (3u8, 8u16, 0u16),
    (4u8, 16u16, 0u16),
    (5u8, 32u16, 32u16),
    (6u8, 64u16, 64u16),
    (7u8, 128u16, 128u16),
    (8u8, 0u16, 0u16),
    (9u8, 512u16, 512u16),
    (10u8, 4u16, 0u16),
    (11u8, 0u16, 0u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 1u16, 1u16),
    (1u8, 2u16, 0u16),
    (2u8, 1028u16, 4u16),
    (3u8, 2056u16, 8u16),
    (4u8, 16u16, 16u16),
    (5u8, 32u16, 32u16),
    (6u8, 64u16, 64u16),
    (7u8, 128u16, 0u16),
    (8u8, 256u16, 256u16),
    (9u8, 512u16, 512u16),
    (10u8, 1028u16, 1024u16),
    (11u8, 2048u16, 2048u16),
    (12u8, 4096u16, 4096u16),
    (0u8, 1u16, 1u16),
    (1u8, 2u16, 2u16),
    (2u8, 1028u16, 4u16),
    (3u8, 2056u16, 8u16),
    (4u8, 16u16, 0u16),
    (5u8, 0u16, 0u16),
    (6u8, 0u16, 0u16),
    (7u8, 128u16, 128u16),
    (8u8, 0u16, 0u16),
    (9u8, 512u16, 512u16),
    (10u8, 1024u16, 0u16),
    (11u8, 2048u16, 0u16),
    (12u8, 4096u16, 0u16),
    (0u8, 1u16, 1u16),
    (1u8, 2u16, 0u16),
    (2u8, 0u16, 0u16),
    (3u8, 0u16, 0u16),
    (4u8, 0u16, 0u16),
    (5u8, 0u16, 0u16),
    (6u8, 0u16, 0u16),
    (7u8, 128u16, 128u16),
    (8u8, 0u16, 0u16),
    (9u8, 512u16, 512u16),
    (10u8, 1024u16, 0u16),
    (11u8, 2048u16, 2048u16),
    (12u8, 4096u16, 0u16),
    (0u8, 0u16, 0u16),
    (1u8, 2u16, 0u16),
    (2u8, 0u16, 0u16),
    (3u8, 8u16, 8u16),
    (4u8, 0u16, 0u16),
];
#[test]
fn masked_prediction_never_turns_compatibility_into_unconditional_truth() {
    let mut counts = [[0usize; 4]; 2];
    let mut proven = 0;
    for &(truth, context, both) in ROWS {
        assert_eq!(both & !context, 0);
        for (stage, mask) in [context, both].into_iter().enumerate() {
            let mut t = Theory::new();
            t.choice("inert-phantom-reference", NAMES).unwrap();
            let lit = NAMES
                .iter()
                .map(|n| t.pick("inert-phantom-reference", n).unwrap())
                .collect::<Vec<_>>();
            for (i, &l) in lit.iter().enumerate() {
                if mask & (1 << i) == 0 {
                    t.known(!l).unwrap();
                }
            }
            let a = t.resolve(
                &Query {
                    why: lit,
                    repairs: 1,
                    consequences: false,
                },
                Limits::DEFAULT,
            );
            let count = mask.count_ones();
            if count == 0 {
                assert_eq!(a.status(), Status::Contradiction);
                assert!(a.conflict().unwrap().proof.is_some());
                counts[stage][0] += 1;
                proven += 1;
                continue;
            }
            assert_eq!(a.status(), Status::Consistent);
            for (i, r) in a.reasons().iter().enumerate() {
                let want = if mask & (1 << i) == 0 {
                    Verdict::RuledOut
                } else if count == 1 {
                    Verdict::Follows
                } else {
                    Verdict::Open
                };
                assert_eq!(r.verdict, want);
                if want != Verdict::Open {
                    assert!(r.proof.is_some());
                    proven += 1;
                }
            }
            if count == 1 {
                counts[stage][1] += 1;
                if mask & (1 << truth) == 0 {
                    counts[stage][3] += 1;
                }
            } else {
                counts[stage][2] += 1;
            }
        }
    }
    println!(
        "counts [refusal, conditional unique, ambiguous, physically false unique]: {counts:?}; checked logical results {proven}"
    );
    assert_eq!(counts, [[51, 94, 11, 5], [86, 70, 0, 0]]);
}

/// Opt-in independent replay directly from the immutable public CSVs, not from
/// the cached masks. No network access, no scanner and no patient data.
#[test]
#[ignore = "requires two public inert phantom CSV files, supplied locally"]
fn measured_phantom_intervals_from_original_csvs() {
    use sha2::{Digest, Sha256};
    let source = std::env::var("INERT_PHANTOM_ROI_CSV").expect("set public ROI CSV path");
    let reference =
        std::env::var("INERT_PHANTOM_REFERENCE_CSV").expect("set public reference CSV path");
    let measured = std::fs::read_to_string(source).unwrap();
    let calibration = std::fs::read_to_string(reference).unwrap();
    assert_eq!(
        Sha256::digest(measured.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        "00583a82c32ceaf1758443a28a58329e75681d8949ef172af0b6c0262d14cd9b"
    );
    assert_eq!(
        Sha256::digest(calibration.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        "22f1d0b6f8dfb7dfefaa18582d72a8b65a18f1523b01f67f1faefc7c609bc6a3"
    );
    fn scaled(v: &str, digits: u32) -> i128 {
        let (whole, part) = v.split_once('.').unwrap_or((v, ""));
        assert!(
            !whole.is_empty()
                && whole.bytes().all(|x| x.is_ascii_digit())
                && part.bytes().all(|x| x.is_ascii_digit())
        );
        assert!(part.len() <= digits as usize);
        whole.parse::<i128>().unwrap() * 10i128.pow(digits)
            + part.parse::<i128>().unwrap_or(0) * 10i128.pow(digits - part.len() as u32)
    }
    let m = measured
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect::<Vec<_>>())
        .filter(|a| a[3] == "MRF")
        .collect::<Vec<_>>();
    let refs = calibration
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    fn label(row: &[&str]) -> String {
        format!("{}|{}", row[7], row[10])
    }
    fn refnumer(rows: &[Vec<&str>], name: &str, modality: &str, temp: i128) -> i128 {
        assert!((1600..=2600).contains(&temp));
        let slot = ((temp - 1600) / 200).min(4);
        let lo = 1600 + 200 * slot;
        let at = |t| {
            rows.iter()
                .find(|r| {
                    r[7] == modality
                        && format!("{}|{}", r[8], r[12]) == name
                        && scaled(r[16], 2) == t
                })
                .unwrap()
        };
        let a = scaled(at(lo)[14], 2);
        let b = scaled(at(lo + 200)[14], 2);
        200 * a + (b - a) * (temp - lo)
    }
    let train = [1, 3, 7, 12, 14];
    let hold = [2, 4, 8, 11, 13, 15];
    let is_admissible = |r: &Vec<&str>| (1600..=2600).contains(&scaled(r[17], 2));
    let training = m
        .iter()
        .filter(|r| train.contains(&r[1].parse::<i32>().unwrap()) && is_admissible(r))
        .collect::<Vec<_>>();
    let test = m
        .iter()
        .filter(|r| {
            hold.contains(&r[1].parse::<i32>().unwrap()) && is_admissible(r) && r[6] == "T1"
        })
        .collect::<Vec<_>>();
    assert_eq!(training.len(), 260);
    assert_eq!(test.len(), 156);
    let mut actual = vec![];
    for a in test {
        let id = label(a);
        let truth = NAMES.iter().position(|&n| n == id).unwrap() as u8;
        let b = m
            .iter()
            .find(|b| b[1] == a[1] && b[5] == a[5] && b[6] == "T2" && label(b) == id)
            .unwrap();
        let mut context = 0u16;
        let mut both = 0u16;
        for (i, &candidate) in NAMES.iter().enumerate() {
            // Compare against each individual training observation, avoiding the
            // precomputed min/max and implementing the interval check directly.
            let agrees = |r: &Vec<&str>| {
                let mut nonnegative = false;
                let mut nonpositive = false;
                let mut count = 0;
                let ref_test = refnumer(&refs, candidate, r[6], scaled(r[17], 2));
                let value = scaled(r[13], 3);
                for x in &training {
                    if x[5] != r[5]
                        || x[6] != r[6]
                        || label(x) != candidate
                        || scaled(x[13], 3) == 0
                    {
                        continue;
                    }
                    let ref_train = refnumer(&refs, candidate, x[6], scaled(x[17], 2));
                    let delta = value * ref_train - scaled(x[13], 3) * ref_test;
                    nonnegative |= delta >= 0;
                    nonpositive |= delta <= 0;
                    count += 1;
                }
                assert_eq!(count, 5);
                nonnegative && nonpositive
            };
            if agrees(a) {
                context |= 1 << i;
                if agrees(b) {
                    both |= 1 << i;
                }
            }
        }
        actual.push((truth, context, both));
    }
    actual.sort_unstable();
    let mut expected = ROWS.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    println!(
        "156 rows and every 13-candidate context/target compatibility set exactly reproduced from source CSVs"
    );
}
