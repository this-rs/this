#![cfg(feature = "french-values")]
use this_voice::french::{Issue, Kind, expand};

fn check(pairs: &[(&str, &str)]) {
    for &(source, want) in pairs {
        let r = expand(source).unwrap_or_else(|e| panic!("{source} {e:?}"));
        assert_eq!(r.spoken, want, "{source}");
        let again = expand(&r.spoken).unwrap();
        assert_eq!(again.spoken, want);
        assert!(again.expansions.is_empty());
    }
}

#[test]
fn same_cardinal_changes_with_context() {
    check(&[
        ("9 ans", "neuf ans"),
        ("9 mois", "neuf mois"),
        ("8 ans", "huit ans"),
        ("1 an", "un an"),
        ("21 ans", "vingt et un ans"),
        ("21 h 05", "vingt et une heures cinq"),
        ("21 €", "vingt et un euros"),
        ("01h00", "une heure"),
        ("00:05", "minuit cinq"),
        ("12 H 05", "midi cinq"),
        ("Code : 021", "Code : zéro deux un"),
        ("code 21", "code deux un"),
        ("Le code est 317.", "Le code est trois un sept."),
        ("007", "zéro zéro sept"),
        ("1ère", "première"),
        ("1er mai", "premier mai"),
        ("Le 1 août", "Le premier août"),
        ("1 seconde", "une seconde"),
        ("80", "quatre-vingts"),
        ("91", "quatre-vingt-onze"),
        ("200", "deux cents"),
        ("201", "deux cent un"),
    ]);
}

#[test]
fn dates_and_times_are_validated_as_whole_tokens() {
    check(&[
        ("2024-02-29", "vingt-neuf février deux mille vingt-quatre"),
        ("01/05/2026", "premier mai deux mille vingt-six"),
        ("1.1.2000", "premier janvier deux mille"),
        (
            "Le 2/8/2025 à 15:09.",
            "Le deux août deux mille vingt-cinq à quinze heures neuf.",
        ),
    ]);
    for s in [
        "29/02/2023",
        "31.04.2000",
        "2023-02-29",
        "00/05/2001",
        "03/04/05",
        "31-12/2025",
    ] {
        assert_eq!(expand(s).unwrap_err().issue, Issue::InvalidDate, "{s}");
    }
    for s in ["24h05", "14:60", "00:001"] {
        assert_eq!(expand(s).unwrap_err().issue, Issue::InvalidTime, "{s}");
    }
}

#[test]
fn currencies_use_integer_minor_units() {
    check(&[
        ("de 1 €", "d’un euro"),
        ("De 1 EUR", "D’un euro"),
        ("solde 1 €", "solde un euro"),
        ("2,01 €", "deux euros un centime"),
        ("0,05€", "cinq centimes"),
        ("12,5 EUR", "douze euros cinquante centimes"),
        ("12€05", "douze euros cinq centimes"),
        ("-1,01 USD", "moins un dollar un cent"),
        ("0,00 €", "zéro euro"),
        (
            "1 234,50 €",
            "mille deux cent trente-quatre euros cinquante centimes",
        ),
        ("1 000 000 €", "un million d’euros"),
        ("2 000 000 €", "deux millions d’euros"),
        ("05 €", "cinq euros"),
        ("9.99 $", "neuf dollars quatre-vingt-dix-neuf cents"),
    ]);
    for s in ["1,000 €", "3.141 €", "5€025", "3€5", "1,5€25"] {
        assert_eq!(expand(s).unwrap_err().issue, Issue::InvalidAmount, "{s}");
    }
}

#[test]
fn precision_sign_and_units_are_preserved() {
    check(&[
        ("+2,50 %", "plus deux virgule cinq zéro pour cent"),
        ("−18 °C", "moins dix-huit degrés Celsius"),
        ("−0,05", "moins zéro virgule zéro cinq"),
        ("3,14", "trois virgule quatorze"),
        ("0,0020", "zéro virgule zéro zéro deux zéro"),
        ("1 m²", "un mètre carré"),
        ("2m³", "deux mètres cubes"),
        ("80 km/h", "quatre-vingts kilomètres par heure"),
        ("2 m/s", "deux mètres par seconde"),
        ("21 min", "vingt et une minutes"),
        ("2,5 kg", "deux virgule cinq kilogrammes"),
        ("1 mL", "un millilitre"),
        ("2 ms", "deux millisecondes"),
        ("1 million", "un million"),
        ("3 mois", "trois mois"),
    ]);
}

#[test]
fn ranges_are_utf8_byte_offsets_and_reconstruct_both_texts() {
    let s = "À 9 h 05, Léa a 21 ans et la note est de 1 €.";
    let r = expand(s).unwrap();
    let parts: Vec<_> = r
        .expansions
        .iter()
        .map(|e| (e.kind, &s[e.source.clone()], &r.spoken[e.spoken.clone()]))
        .collect();
    assert_eq!(
        parts,
        [
            (Kind::Time, "9 h 05", "neuf heures cinq"),
            (Kind::Age, "21 ans", "vingt et un ans"),
            (Kind::Amount, "de 1 €", "d’un euro")
        ]
    );
    let mut rebuilt = s.to_string();
    for e in r.expansions.iter().rev() {
        rebuilt.replace_range(e.source.clone(), &r.spoken[e.spoken.clone()]);
    }
    assert_eq!(rebuilt, r.spoken);
    assert_eq!(expand("Léa à 25:05").unwrap_err().byte, "Léa à ".len());
    assert_eq!(
        expand("C’est vous, monsieur Geoffroy.").unwrap().spoken,
        "C’est vous, monsieur Geoffroy."
    );
}

#[test]
fn ambiguous_values_and_identifiers_are_not_truncated() {
    for s in [
        "−−12",
        "1/2",
        "3-4",
        "A350",
        "4e3",
        "2.1.3",
        "1,2,3",
        "15:03:54",
        "2mystère",
        "1,2 ans",
        "2 km/hx",
        "-5 ans",
        "9999999999999999",
    ] {
        assert!(expand(s).is_err(), "{s}");
    }
}

#[test]
fn every_minute_and_every_cent_is_distinct() {
    use std::collections::BTreeSet;
    let times: BTreeSet<_> = (0..1440)
        .map(|t| {
            expand(&format!("{:02}:{:02}", t / 60, t % 60))
                .unwrap()
                .spoken
        })
        .collect();
    assert_eq!(times.len(), 1440);
    let money: BTreeSet<_> = (0..100)
        .map(|n| {
            let compact = expand(&format!("7€{n:02}")).unwrap().spoken;
            assert_eq!(compact, expand(&format!("7,{n:02} €")).unwrap().spoken);
            compact
        })
        .collect();
    assert_eq!(money.len(), 100);
}

#[test]
fn time_variants_preserve_the_time_of_day() {
    use this_voice::french::{ClockStyle, expand_with_clock};
    for (time, conversation, explicit) in [
        ("00:30", "minuit et demi", "minuit trente minutes"),
        ("12:30", "midi et demi", "midi trente minutes"),
        (
            "21:15",
            "neuf heures et quart du soir",
            "vingt et une heures quinze minutes",
        ),
        (
            "09:15",
            "neuf heures et quart du matin",
            "neuf heures quinze minutes",
        ),
        (
            "13h30",
            "une heure et demie de l’après-midi",
            "treize heures trente minutes",
        ),
        (
            "16:01",
            "quatre heures une de l’après-midi",
            "seize heures une minute",
        ),
    ] {
        for (style, expected) in [
            (ClockStyle::Conversation, conversation),
            (ClockStyle::ExplicitMinutes, explicit),
        ] {
            let text = format!("{time} et 3,50 €");
            assert_eq!(
                expand_with_clock(&text, style).unwrap().spoken,
                format!("{expected} et trois euros cinquante centimes")
            );
        }
    }
}
