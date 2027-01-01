//! #681 additive test-only extension. Physical phantom published ROI summaries,
//! no patient, device operation, raw signal or generalization claim.
//! A score changes checking order, never the truth set; incomplete checks
//! remain unresolved. Empirical intervals are not physical confidence bounds.
use std::cmp::Ordering;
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
const ALL: u16 = (1 << 13) - 1;
// Raw T1/T2 row numbers, session, dictionary (0=1500,1=3000), label,
// old full train mask [context,both], raw/learned context top1 labels,
// 3-fit/2-cal masks [context narrow,context calibrated,both narrow,both calibrated].
type Row = (u16, u16, u8, u8, u8, [u16; 2], [u8; 2], [u16; 4]);
const ROWS: &[Row] = &[
    (92, 105, 2, 0, 5, [32, 32], [6, 5], [0, 32, 0, 32]),
    (93, 106, 2, 0, 6, [64, 64], [6, 6], [64, 64, 64, 64]),
    (94, 107, 2, 0, 7, [0, 0], [0, 7], [0, 0, 0, 0]),
    (95, 108, 2, 0, 8, [256, 256], [9, 8], [256, 256, 256, 256]),
    (96, 109, 2, 0, 9, [0, 0], [1, 9], [0, 514, 0, 512]),
    (97, 110, 2, 0, 10, [0, 0], [2, 10], [0, 1024, 0, 1024]),
    (98, 111, 2, 0, 11, [0, 0], [3, 11], [0, 2048, 0, 2048]),
    (
        99,
        112,
        2,
        0,
        12,
        [4096, 4096],
        [12, 12],
        [4096, 4096, 4096, 4096],
    ),
    (113, 100, 2, 0, 0, [129, 1], [0, 0], [1, 129, 1, 1]),
    (114, 101, 2, 0, 1, [512, 0], [1, 1], [512, 2, 0, 2]),
    (115, 102, 2, 0, 2, [4, 0], [2, 2], [0, 4, 0, 4]),
    (116, 103, 2, 0, 3, [8, 8], [3, 3], [0, 8, 0, 8]),
    (117, 104, 2, 0, 4, [0, 0], [4, 4], [0, 16, 0, 16]),
    (118, 131, 2, 1, 5, [0, 0], [6, 5], [0, 32, 0, 32]),
    (119, 132, 2, 1, 6, [0, 0], [6, 6], [0, 0, 0, 0]),
    (120, 133, 2, 1, 7, [0, 0], [0, 7], [0, 0, 0, 0]),
    (121, 134, 2, 1, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (122, 135, 2, 1, 9, [512, 512], [1, 9], [0, 512, 0, 512]),
    (
        123,
        136,
        2,
        1,
        10,
        [1024, 0],
        [2, 10],
        [1024, 1024, 0, 1024],
    ),
    (124, 137, 2, 1, 11, [0, 0], [3, 11], [0, 2048, 0, 2048]),
    (125, 138, 2, 1, 12, [4096, 0], [4, 12], [0, 4096, 0, 4096]),
    (139, 126, 2, 1, 0, [129, 1], [0, 7], [129, 129, 1, 1]),
    (140, 127, 2, 1, 1, [0, 0], [1, 1], [0, 0, 0, 0]),
    (141, 128, 2, 1, 2, [0, 0], [2, 2], [0, 0, 0, 0]),
    (142, 129, 2, 1, 3, [8, 0], [3, 3], [0, 8, 0, 8]),
    (143, 130, 2, 1, 4, [0, 0], [4, 4], [0, 16, 0, 16]),
    (248, 261, 4, 0, 5, [32, 32], [6, 5], [32, 32, 32, 32]),
    (249, 262, 4, 0, 6, [0, 0], [6, 6], [0, 64, 0, 64]),
    (250, 263, 4, 0, 7, [128, 128], [0, 7], [0, 129, 0, 128]),
    (251, 264, 4, 0, 8, [256, 256], [9, 8], [256, 256, 256, 256]),
    (252, 265, 4, 0, 9, [512, 512], [1, 9], [512, 512, 512, 512]),
    (
        253,
        266,
        4,
        0,
        10,
        [1024, 1024],
        [2, 10],
        [1024, 1024, 1024, 1024],
    ),
    (
        254,
        267,
        4,
        0,
        11,
        [2048, 2048],
        [3, 11],
        [2048, 2048, 2048, 2048],
    ),
    (
        255,
        268,
        4,
        0,
        12,
        [4096, 0],
        [12, 12],
        [4096, 4096, 0, 4096],
    ),
    (269, 256, 4, 0, 0, [1, 1], [0, 0], [0, 129, 0, 1]),
    (270, 257, 4, 0, 1, [0, 0], [1, 9], [0, 512, 0, 0]),
    (271, 258, 4, 0, 2, [4, 4], [2, 2], [0, 4, 0, 4]),
    (272, 259, 4, 0, 3, [8, 8], [3, 3], [8, 8, 0, 8]),
    (273, 260, 4, 0, 4, [16, 16], [4, 4], [16, 16, 16, 16]),
    (274, 287, 4, 1, 5, [32, 32], [6, 5], [0, 32, 0, 32]),
    (275, 288, 4, 1, 6, [64, 64], [6, 6], [64, 64, 64, 64]),
    (276, 289, 4, 1, 7, [128, 128], [0, 7], [0, 128, 0, 128]),
    (277, 290, 4, 1, 8, [256, 0], [9, 8], [256, 256, 0, 256]),
    (278, 291, 4, 1, 9, [514, 512], [1, 9], [512, 514, 512, 512]),
    (
        279,
        292,
        4,
        1,
        10,
        [1024, 0],
        [2, 10],
        [1024, 1024, 0, 1024],
    ),
    (
        280,
        293,
        4,
        1,
        11,
        [2048, 2048],
        [3, 11],
        [2048, 2048, 2048, 2048],
    ),
    (
        281,
        294,
        4,
        1,
        12,
        [4096, 4096],
        [12, 12],
        [4096, 4096, 0, 4096],
    ),
    (295, 282, 4, 1, 0, [1, 1], [0, 0], [0, 129, 0, 1]),
    (296, 283, 4, 1, 1, [512, 0], [1, 9], [512, 512, 0, 0]),
    (297, 284, 4, 1, 2, [4, 4], [2, 2], [0, 4, 0, 4]),
    (298, 285, 4, 1, 3, [8, 8], [12, 3], [8, 8, 0, 8]),
    (299, 286, 4, 1, 4, [16, 0], [4, 4], [16, 16, 0, 16]),
    (560, 573, 8, 0, 5, [0, 0], [6, 5], [0, 32, 0, 32]),
    (561, 574, 8, 0, 6, [64, 64], [6, 6], [64, 64, 64, 64]),
    (562, 575, 8, 0, 7, [1, 0], [0, 0], [1, 129, 0, 128]),
    (563, 576, 8, 0, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (564, 577, 8, 0, 9, [0, 0], [1, 1], [0, 2, 0, 0]),
    (565, 578, 8, 0, 10, [1024, 0], [2, 10], [1024, 0, 0, 0]),
    (
        566,
        579,
        8,
        0,
        11,
        [2048, 2048],
        [3, 11],
        [2048, 0, 2048, 0],
    ),
    (
        567,
        580,
        8,
        0,
        12,
        [4096, 4096],
        [12, 12],
        [4096, 4096, 4096, 4096],
    ),
    (581, 568, 8, 0, 0, [129, 1], [0, 7], [1, 129, 1, 1]),
    (582, 569, 8, 0, 1, [512, 0], [1, 9], [512, 514, 0, 2]),
    (583, 570, 8, 0, 2, [4, 4], [2, 2], [4, 4, 4, 4]),
    (584, 571, 8, 0, 3, [8, 8], [3, 3], [8, 8, 8, 8]),
    (585, 572, 8, 0, 4, [0, 0], [4, 4], [0, 0, 0, 0]),
    (586, 599, 8, 1, 5, [32, 32], [6, 5], [32, 32, 32, 32]),
    (587, 600, 8, 1, 6, [64, 64], [6, 6], [64, 64, 0, 64]),
    (588, 601, 8, 1, 7, [129, 128], [0, 0], [1, 129, 0, 128]),
    (589, 602, 8, 1, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (590, 603, 8, 1, 9, [0, 0], [1, 1], [0, 514, 0, 512]),
    (591, 604, 8, 1, 10, [0, 0], [2, 10], [0, 0, 0, 0]),
    (592, 605, 8, 1, 11, [0, 0], [3, 11], [0, 2048, 0, 2048]),
    (
        593,
        606,
        8,
        1,
        12,
        [4096, 4096],
        [12, 12],
        [4096, 4096, 4096, 4096],
    ),
    (607, 594, 8, 1, 0, [129, 0], [0, 0], [1, 129, 0, 1]),
    (608, 595, 8, 1, 1, [2, 0], [1, 1], [2, 2, 0, 2]),
    (609, 596, 8, 1, 2, [4, 4], [2, 2], [4, 4, 4, 4]),
    (610, 597, 8, 1, 3, [8, 8], [3, 3], [8, 8, 8, 8]),
    (611, 598, 8, 1, 4, [0, 0], [4, 4], [0, 16, 0, 16]),
    (716, 729, 11, 0, 5, [32, 0], [6, 5], [32, 32, 0, 32]),
    (717, 730, 11, 0, 6, [0, 0], [6, 6], [0, 0, 0, 0]),
    (718, 731, 11, 0, 7, [0, 0], [7, 7], [0, 128, 0, 128]),
    (719, 732, 11, 0, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (720, 733, 11, 0, 9, [512, 0], [1, 9], [512, 512, 0, 512]),
    (
        721,
        734,
        11,
        0,
        10,
        [1024, 1024],
        [10, 10],
        [1024, 1024, 1024, 1024],
    ),
    (
        722,
        735,
        11,
        0,
        11,
        [2048, 0],
        [3, 11],
        [2048, 2048, 0, 2048],
    ),
    (
        723,
        736,
        11,
        0,
        12,
        [4096, 0],
        [4, 12],
        [4096, 4096, 0, 4096],
    ),
    (737, 724, 11, 0, 0, [0, 0], [0, 0], [0, 1, 0, 0]),
    (738, 725, 11, 0, 1, [2, 0], [1, 1], [0, 2, 0, 2]),
    (739, 726, 11, 0, 2, [0, 0], [10, 2], [0, 0, 0, 0]),
    (740, 727, 11, 0, 3, [8, 8], [3, 3], [8, 8, 8, 8]),
    (741, 728, 11, 0, 4, [16, 16], [4, 4], [0, 16, 0, 16]),
    (742, 755, 11, 1, 5, [0, 0], [6, 5], [0, 32, 0, 32]),
    (743, 756, 11, 1, 6, [0, 0], [6, 6], [0, 0, 0, 0]),
    (744, 757, 11, 1, 7, [0, 0], [7, 7], [0, 128, 0, 128]),
    (745, 758, 11, 1, 8, [0, 0], [9, 8], [0, 0, 0, 0]),
    (746, 759, 11, 1, 9, [0, 0], [1, 9], [0, 512, 0, 512]),
    (
        747,
        760,
        11,
        1,
        10,
        [1024, 1024],
        [10, 10],
        [1024, 1024, 1024, 1024],
    ),
    (
        748,
        761,
        11,
        1,
        11,
        [2048, 0],
        [3, 11],
        [2048, 2048, 0, 2048],
    ),
    (
        749,
        762,
        11,
        1,
        12,
        [4096, 0],
        [4, 12],
        [4096, 4096, 0, 4096],
    ),
    (763, 750, 11, 1, 0, [0, 0], [0, 0], [0, 1, 0, 0]),
    (764, 751, 11, 1, 1, [0, 0], [1, 1], [0, 0, 0, 0]),
    (765, 752, 11, 1, 2, [0, 0], [10, 2], [0, 0, 0, 0]),
    (766, 753, 11, 1, 3, [8, 0], [3, 3], [8, 8, 0, 8]),
    (767, 754, 11, 1, 4, [16, 0], [4, 4], [16, 16, 0, 16]),
    (872, 885, 13, 0, 5, [32, 32], [6, 5], [32, 32, 32, 32]),
    (873, 886, 13, 0, 6, [64, 64], [6, 6], [64, 64, 64, 64]),
    (874, 887, 13, 0, 7, [128, 128], [7, 7], [128, 128, 128, 128]),
    (875, 888, 13, 0, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (876, 889, 13, 0, 9, [512, 512], [1, 9], [512, 512, 0, 512]),
    (877, 890, 13, 0, 10, [4, 0], [2, 2], [4, 1028, 0, 1024]),
    (878, 891, 13, 0, 11, [0, 0], [3, 11], [0, 2048, 0, 2048]),
    (
        879,
        892,
        13,
        0,
        12,
        [4096, 4096],
        [4, 12],
        [4096, 4112, 4096, 4096],
    ),
    (893, 880, 13, 0, 0, [1, 1], [0, 0], [0, 1, 0, 1]),
    (894, 881, 13, 0, 1, [2, 0], [1, 1], [2, 2, 0, 2]),
    (895, 882, 13, 0, 2, [1028, 4], [2, 10], [1024, 1028, 0, 4]),
    (896, 883, 13, 0, 3, [2056, 8], [3, 3], [2048, 2056, 0, 8]),
    (897, 884, 13, 0, 4, [16, 16], [4, 4], [0, 16, 0, 16]),
    (898, 911, 13, 1, 5, [32, 32], [6, 5], [0, 32, 0, 32]),
    (899, 912, 13, 1, 6, [64, 64], [6, 6], [64, 64, 0, 64]),
    (900, 913, 13, 1, 7, [128, 0], [7, 7], [128, 128, 0, 128]),
    (901, 914, 13, 1, 8, [256, 256], [9, 8], [256, 256, 256, 256]),
    (902, 915, 13, 1, 9, [512, 512], [1, 9], [512, 512, 0, 512]),
    (
        903,
        916,
        13,
        1,
        10,
        [1028, 1024],
        [2, 10],
        [4, 1028, 0, 1024],
    ),
    (
        904,
        917,
        13,
        1,
        11,
        [2048, 2048],
        [3, 11],
        [0, 2048, 0, 2048],
    ),
    (
        905,
        918,
        13,
        1,
        12,
        [4096, 4096],
        [4, 12],
        [4096, 4096, 4096, 4096],
    ),
    (919, 906, 13, 1, 0, [1, 1], [0, 0], [0, 1, 0, 1]),
    (920, 907, 13, 1, 1, [2, 2], [1, 1], [2, 2, 0, 2]),
    (921, 908, 13, 1, 2, [1028, 4], [2, 2], [1024, 1028, 0, 4]),
    (922, 909, 13, 1, 3, [2056, 8], [3, 3], [2048, 2056, 0, 8]),
    (923, 910, 13, 1, 4, [16, 0], [4, 4], [0, 16, 0, 16]),
    (1028, 1041, 15, 0, 5, [0, 0], [6, 5], [0, 32, 0, 32]),
    (1029, 1042, 15, 0, 6, [0, 0], [6, 6], [0, 64, 0, 64]),
    (1030, 1043, 15, 0, 7, [128, 128], [7, 7], [0, 128, 0, 128]),
    (1031, 1044, 15, 0, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (1032, 1045, 15, 0, 9, [512, 512], [1, 9], [512, 512, 0, 512]),
    (1033, 1046, 15, 0, 10, [1024, 0], [10, 10], [1024, 0, 0, 0]),
    (1034, 1047, 15, 0, 11, [2048, 0], [11, 11], [2048, 0, 0, 0]),
    (
        1035,
        1048,
        15,
        0,
        12,
        [4096, 0],
        [12, 12],
        [4096, 4096, 0, 4096],
    ),
    (1049, 1036, 15, 0, 0, [1, 1], [0, 0], [0, 1, 0, 1]),
    (1050, 1037, 15, 0, 1, [2, 0], [1, 1], [0, 2, 0, 2]),
    (1051, 1038, 15, 0, 2, [0, 0], [11, 2], [0, 0, 0, 0]),
    (1052, 1039, 15, 0, 3, [0, 0], [3, 3], [0, 0, 0, 0]),
    (1053, 1040, 15, 0, 4, [0, 0], [4, 4], [0, 0, 0, 0]),
    (1054, 1067, 15, 1, 5, [0, 0], [6, 5], [0, 32, 0, 32]),
    (1055, 1068, 15, 1, 6, [0, 0], [6, 6], [0, 64, 0, 64]),
    (1056, 1069, 15, 1, 7, [128, 128], [0, 7], [0, 128, 0, 128]),
    (1057, 1070, 15, 1, 8, [0, 0], [9, 8], [0, 256, 0, 256]),
    (
        1058,
        1071,
        15,
        1,
        9,
        [512, 512],
        [1, 9],
        [512, 512, 512, 512],
    ),
    (1059, 1072, 15, 1, 10, [1024, 0], [10, 10], [1024, 0, 0, 0]),
    (
        1060,
        1073,
        15,
        1,
        11,
        [2048, 2048],
        [3, 11],
        [2048, 2048, 0, 2048],
    ),
    (
        1061,
        1074,
        15,
        1,
        12,
        [4096, 0],
        [12, 12],
        [4096, 4096, 0, 4096],
    ),
    (1075, 1062, 15, 1, 0, [0, 0], [0, 0], [0, 1, 0, 1]),
    (1076, 1063, 15, 1, 1, [2, 0], [1, 1], [2, 2, 0, 2]),
    (1077, 1064, 15, 1, 2, [0, 0], [11, 2], [0, 0, 0, 0]),
    (1078, 1065, 15, 1, 3, [8, 8], [12, 3], [8, 8, 8, 8]),
    (1079, 1066, 15, 1, 4, [0, 0], [4, 4], [0, 0, 0, 0]),
];

fn check_conditional(mask: u16) {
    let mut t = Theory::new();
    t.choice("inert-phantom-reference", NAMES).unwrap();
    let lit: Vec<_> = NAMES
        .iter()
        .map(|n| t.pick("inert-phantom-reference", n).unwrap())
        .collect();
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
        return;
    }
    assert_eq!(a.status(), Status::Consistent);
    for (i, r) in a.reasons().iter().enumerate() {
        let expected = if mask & (1 << i) == 0 {
            Verdict::RuledOut
        } else if count == 1 {
            Verdict::Follows
        } else {
            Verdict::Open
        };
        assert_eq!(r.verdict, expected);
        if expected != Verdict::Open {
            assert!(r.proof.is_some());
        }
    }
}
#[derive(Default, Debug)]
struct Counts {
    truth: usize,
    empty: usize,
    unique: usize,
    false_unique: usize,
    ambiguous: usize,
    size: usize,
}
impl Counts {
    fn record(&mut self, mask: u16, truth: u8) {
        let n = mask.count_ones() as usize;
        let contains = mask & (1 << truth) != 0;
        self.truth += usize::from(contains);
        self.empty += usize::from(n == 0);
        self.unique += usize::from(n == 1);
        self.false_unique += usize::from(n == 1 && !contains);
        self.ambiguous += usize::from(n > 1);
        self.size += n;
    }
    fn values(&self) -> [usize; 6] {
        [
            self.truth,
            self.empty,
            self.unique,
            self.false_unique,
            self.ambiguous,
            self.size,
        ]
    }
}
#[test]
fn calibrated_full_sets_and_score_prefixes_are_different_contracts() {
    let mut counts: [Counts; 4] = std::array::from_fn(|_| Counts::default());
    let mut losses = [[0usize; 2]; 2];
    let mut prior_false_unique = [[0usize; 2]; 2];
    for &(_, _, _, _, truth, full, top, calibrated) in ROWS {
        assert_eq!(full[1] & !full[0], 0);
        assert_eq!(calibrated[2] & !calibrated[0], 0);
        assert_eq!(calibrated[3] & !calibrated[1], 0);
        for (i, &mask) in calibrated.iter().enumerate() {
            counts[i].record(mask, truth);
            check_conditional(mask);
        }
        for (stage, &mask) in full.iter().enumerate() {
            for (method, &rank) in top.iter().enumerate() {
                let prefix = 1u16 << rank;
                let found = mask & prefix;
                losses[stage][method] +=
                    usize::from(mask & (1 << truth) != 0 && found & (1 << truth) == 0);
                prior_false_unique[stage][method] +=
                    usize::from(found != 0 && found & (1 << truth) == 0);
                // Only inspected and incompatible is negative evidence. The 12
                // unvisited alternatives are not negatives, even if low scored.
                let not_ruled_out = ALL & !(prefix & !mask);
                assert!(not_ruled_out.count_ones() >= 12);
                check_conditional(not_ruled_out);
            }
        }
    }
    assert_eq!(losses, [[42, 4], [31, 4]]);
    assert_eq!(prior_false_unique, [[5, 8], [0, 0]]);
    let actual = counts.each_ref().map(Counts::values);
    assert_eq!(
        actual,
        [
            [69, 76, 79, 11, 1, 81],
            [130, 23, 113, 3, 20, 153],
            [35, 121, 35, 0, 0, 35],
            [128, 28, 128, 0, 0, 128]
        ]
    );
}

// No automatic download. Identical immutable public CSVs as original #681.
fn scaled(v: &str, digits: u32) -> i128 {
    let (a, b) = v.split_once('.').unwrap_or((v, ""));
    assert!(
        !a.is_empty()
            && a.bytes().all(|x| x.is_ascii_digit())
            && b.bytes().all(|x| x.is_ascii_digit())
    );
    assert!(b.len() <= digits as usize);
    a.parse::<i128>().unwrap() * 10i128.pow(digits)
        + b.parse::<i128>().unwrap_or(0) * 10i128.pow(digits - b.len() as u32)
}
fn label(row: &[&str]) -> String {
    format!("{}|{}", row[7], row[10])
}
fn refnumer(rows: &[Vec<&str>], name: &str, modality: &str, temp: i128) -> i128 {
    assert!((1600..=2600).contains(&temp));
    let lo = 1600 + 200 * ((temp - 1600) / 200).min(4);
    let at = |t| {
        rows.iter()
            .find(|r| {
                r[7] == modality && format!("{}|{}", r[8], r[12]) == name && scaled(r[16], 2) == t
            })
            .unwrap()
    };
    let a = scaled(at(lo)[14], 2);
    let b = scaled(at(lo + 200)[14], 2);
    200 * a + (b - a) * (temp - lo)
}
// Ratio is scaled by a common 1/20 factor, which cancels in every check.
type Rat = (i128, i128);
fn compare(a: Rat, b: Rat) -> Ordering {
    a.0.checked_mul(b.1)
        .unwrap()
        .cmp(&b.0.checked_mul(a.1).unwrap())
}
fn distance(a: Rat, b: Rat) -> Rat {
    let n =
        a.0.checked_mul(b.1)
            .unwrap()
            .checked_sub(b.0.checked_mul(a.1).unwrap())
            .unwrap()
            .abs();
    (n, a.1.checked_mul(b.1).unwrap())
}
fn ratio(refs: &[Vec<&str>], row: &[&str], id: &str) -> Rat {
    let d = refnumer(refs, id, row[6], scaled(row[17], 2));
    assert!(d > 0);
    (scaled(row[13], 3), d)
}
fn values(refs: &[Vec<&str>], rows: &[&Vec<&str>], r: &[&str], id: &str) -> Vec<Rat> {
    let mut v: Vec<_> = rows
        .iter()
        .filter(|x| x[5] == r[5] && x[6] == r[6] && label(x) == id && scaled(x[13], 3) > 0)
        .map(|x| ratio(refs, x, id))
        .collect();
    v.sort_by(|a, b| compare(*a, *b));
    v
}
fn median3(refs: &[Vec<&str>], rows: &[&Vec<&str>], r: &[&str], id: &str) -> Rat {
    let v = values(refs, rows, r, id);
    assert_eq!(v.len(), 3);
    v[1]
}
#[test]
#[ignore = "requires two immutable public inert phantom CSV files, supplied locally"]
fn calibrated_masks_recompute_with_raw_row_identity_and_no_holdout_fit() {
    use sha2::{Digest, Sha256};
    let read = |var: &str, sha: &str| {
        let s = std::fs::read_to_string(std::env::var(var).unwrap()).unwrap();
        assert_eq!(
            Sha256::digest(s.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            sha
        );
        s
    };
    let measured = read(
        "INERT_PHANTOM_ROI_CSV",
        "00583a82c32ceaf1758443a28a58329e75681d8949ef172af0b6c0262d14cd9b",
    );
    let calibration = read(
        "INERT_PHANTOM_REFERENCE_CSV",
        "22f1d0b6f8dfb7dfefaa18582d72a8b65a18f1523b01f67f1faefc7c609bc6a3",
    );
    let m: Vec<_> = measured
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect::<Vec<_>>())
        .filter(|a| a[3] == "MRF")
        .collect();
    let refs: Vec<_> = calibration
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect::<Vec<_>>())
        .collect();
    let admiss = |r: &Vec<&str>| (1600..=2600).contains(&scaled(r[17], 2));
    let fit_ids = [1, 7, 14];
    let cal_ids = [3, 12];
    let hold_ids = [2, 4, 8, 11, 13, 15];
    let select = |ids: &[i32]| {
        m.iter()
            .filter(|r| admiss(r) && ids.contains(&r[1].parse::<i32>().unwrap()))
            .collect::<Vec<_>>()
    };
    let fit = select(&fit_ids);
    let cal = select(&cal_ids);
    let hold = select(&hold_ids);
    assert_eq!((fit.len(), cal.len(), hold.len()), (156, 104, 312));
    let mut all_train = fit.clone();
    all_train.extend(cal.iter().copied());
    let mut seen = std::collections::BTreeSet::new();
    // Grouped residual radii from the two calibration sessions only.
    let mut radii = std::collections::BTreeMap::new();
    for r in &cal {
        let k = (r[5], r[6]);
        let id = label(r);
        let d = distance(ratio(&refs, r, &id), median3(&refs, &fit, r, &id));
        radii
            .entry(k)
            .and_modify(|v: &mut Rat| {
                if compare(d, *v) == Ordering::Greater {
                    *v = d;
                }
            })
            .or_insert(d);
    }
    assert_eq!(radii.len(), 4);
    for &(id1, id2, session, method, truth, old, top, masks) in ROWS {
        assert!(seen.insert(id1));
        assert!(seen.insert(id2));
        let by_id = |id: u16| {
            *hold
                .iter()
                .find(|r| r[0].parse::<u16>().unwrap() == id)
                .unwrap()
        };
        let a = by_id(id1);
        let b = by_id(id2);
        let expected_method = if method == 0 { "MRF 1500" } else { "MRF 3000" };
        assert_eq!((a[1], a[5], a[6], label(a)), (b[1], b[5], "T1", label(b)));
        assert_eq!(b[6], "T2");
        assert_eq!(a[1].parse::<u8>().unwrap(), session);
        assert_eq!(a[5], expected_method);
        assert_eq!(label(a), NAMES[truth as usize]);
        assert_eq!(a[17], b[17]);
        let mut got = [0u16; 4];
        let mut old_got = [0u16; 2];
        let mut scores = [Vec::new(), Vec::new()];
        for (i, &c) in NAMES.iter().enumerate() {
            let agrees = |r: &Vec<&str>, widen: bool| {
                let q = ratio(&refs, r, c);
                if widen {
                    compare(
                        distance(q, median3(&refs, &fit, r, c)),
                        radii[&(r[5], r[6])],
                    ) != Ordering::Greater
                } else {
                    let v = values(&refs, &fit, r, c);
                    assert_eq!(v.len(), 3);
                    compare(q, v[0]) != Ordering::Less && compare(q, v[2]) != Ordering::Greater
                }
            };
            for w in 0..2 {
                if agrees(a, w == 1) {
                    got[w] |= 1 << i;
                    if agrees(b, w == 1) {
                        got[2 + w] |= 1 << i;
                    }
                }
            }
            let old_agrees = |r: &Vec<&str>| {
                let q = ratio(&refs, r, c);
                let v = values(&refs, &all_train, r, c);
                assert_eq!(v.len(), 5);
                compare(q, v[0]) != Ordering::Less && compare(q, v[4]) != Ordering::Greater
            };
            if old_agrees(a) {
                old_got[0] |= 1 << i;
                if old_agrees(b) {
                    old_got[1] |= 1 << i;
                }
            }
            // Ranking is heuristic only, not the exact interval test. No T2 or
            // holdout label is used to score candidate identity from T1.
            let expected = refnumer(&refs, c, "T1", scaled(a[17], 2)) as f64 / 20_000.;
            let v = values(&refs, &all_train, a, c);
            assert_eq!(v.len(), 5);
            let bias = 20. * v[2].0 as f64 / v[2].1 as f64;
            let actual = scaled(a[13], 3) as f64 / 1000.;
            for (j, p) in [expected, expected * bias].into_iter().enumerate() {
                scores[j].push((i, (actual - p).abs() / p));
            }
        }
        for j in 0..2 {
            scores[j].sort_by(|a, b| a.1.total_cmp(&b.1));
            assert_eq!(scores[j][0].0, top[j] as usize);
        }
        assert_eq!(got, masks);
        assert_eq!(old_got, old);
    }
    assert_eq!(seen.len(), hold.len());
}
