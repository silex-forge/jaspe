//! Le magasin de réglages, vu de ses appelants : schéma, droits,
//! validation, abonnements, fichier.

use jaspe_reglages::{
    Access, Choice, Error, Initial, Invalid, KeyDef, Kind, Label, Schema, SchemaError, Store,
    Value, file,
};

const fn label(key: &'static str, fr: &'static str) -> Label {
    Label { key, fr }
}

const THEMES: &[Choice] = &[
    Choice {
        id: "sombre",
        label: label("essai-sombre", "Sombre"),
    },
    Choice {
        id: "clair",
        label: label("essai-clair", "Clair"),
    },
];

static NOTES: Schema = Schema {
    owner: "notes",
    keys: &[
        KeyDef {
            id: "notes.theme",
            kind: Kind::Choice(THEMES),
            initial: Initial::Choice("sombre"),
            label: label("notes-theme", "Thème"),
            keywords: &["couleur", "sombre", "clair"],
        },
        KeyDef {
            id: "notes.taille",
            kind: Kind::Int { min: 8, max: 72 },
            initial: Initial::Int(14),
            label: label("notes-taille", "Taille du texte"),
            keywords: &["police"],
        },
        KeyDef {
            id: "notes.retour",
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label("notes-retour", "Retour à la ligne"),
            keywords: &[],
        },
        KeyDef {
            id: "notes.signature",
            kind: Kind::Text { max: 16 },
            initial: Initial::Text(""),
            label: label("notes-signature", "Signature"),
            keywords: &[],
        },
    ],
};

static FILES: Schema = Schema {
    owner: "fichiers",
    keys: &[KeyDef {
        id: "fichiers.caches",
        kind: Kind::Bool,
        initial: Initial::Bool(false),
        label: label("fichiers-caches", "Fichiers cachés"),
        keywords: &["masqués"],
    }],
};

fn store() -> Store {
    Store::new(&[&NOTES, &FILES]).unwrap()
}

#[test]
fn initial_values_come_from_the_schema() {
    let s = store();
    assert_eq!(
        s.get("notes", "notes.theme"),
        Ok(Value::Choice("sombre".into()))
    );
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(14)));
    assert_eq!(s.get("notes", "notes.retour"), Ok(Value::Bool(true)));
    assert_eq!(
        s.get("notes", "notes.signature"),
        Ok(Value::Text("".into()))
    );
}

#[test]
fn an_application_reads_and_writes_only_its_own_keys() {
    let mut s = store();
    assert_eq!(s.set("notes", "notes.taille", Value::Int(20)), Ok(true));
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(20)));
    assert_eq!(s.get("fichiers", "notes.taille"), Err(Error::Denied));
    assert_eq!(
        s.set("fichiers", "notes.taille", Value::Int(9)),
        Err(Error::Denied)
    );
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(20)));
}

#[test]
fn an_unknown_key_is_said_unknown_to_everyone() {
    let s = store();
    assert_eq!(s.get("notes", "notes.inconnue"), Err(Error::UnknownKey));
    assert_eq!(s.get("fichiers", "notes.inconnue"), Err(Error::UnknownKey));
}

#[test]
fn a_grant_gives_read_or_write_on_a_prefix_and_is_revoked() {
    let mut s = store();
    s.grant("reglages", "notes", Access::Read).unwrap();
    assert_eq!(s.get("reglages", "notes.taille"), Ok(Value::Int(14)));
    assert_eq!(
        s.set("reglages", "notes.taille", Value::Int(9)),
        Err(Error::Denied)
    );
    s.grant("reglages", "notes.taille", Access::Write).unwrap();
    assert_eq!(s.set("reglages", "notes.taille", Value::Int(9)), Ok(true));
    // Le préfixe suit les segments : « notes.taille » ne couvre pas
    // « notes.tailleur », ni « note » « notes ».
    assert_eq!(
        s.set("reglages", "notes.retour", Value::Bool(false)),
        Err(Error::Denied)
    );
    s.grant("autre", "note", Access::Read).unwrap();
    assert_eq!(s.get("autre", "notes.taille"), Err(Error::Denied));
    s.revoke("reglages", "notes");
    s.revoke("reglages", "notes.taille");
    assert_eq!(s.get("reglages", "notes.taille"), Err(Error::Denied));
}

#[test]
fn a_bad_value_is_refused_and_the_old_one_stays() {
    let mut s = store();
    let cases = [
        ("notes.taille", Value::Int(7), Invalid::OutOfRange),
        ("notes.taille", Value::Int(73), Invalid::OutOfRange),
        ("notes.taille", Value::Bool(true), Invalid::Type),
        (
            "notes.theme",
            Value::Choice("rose".into()),
            Invalid::NoSuchChoice,
        ),
        ("notes.theme", Value::Text("clair".into()), Invalid::Type),
        (
            "notes.signature",
            Value::Text("x".repeat(17)),
            Invalid::TooLong,
        ),
        (
            "notes.signature",
            Value::Text("a\nb".into()),
            Invalid::Control,
        ),
    ];
    for (key, value, why) in cases {
        let before = s.get("notes", key).unwrap();
        assert_eq!(
            s.set("notes", key, value),
            Err(Error::Invalid(why)),
            "{key}"
        );
        assert_eq!(s.get("notes", key), Ok(before));
    }
    assert_eq!(s.set("notes", "notes.taille", Value::Int(72)), Ok(true));
    assert_eq!(s.set("notes", "notes.taille", Value::Int(8)), Ok(true));
    assert_eq!(
        s.set("notes", "notes.signature", Value::Text("é".repeat(8))),
        Ok(true)
    );
}

#[test]
fn setting_the_same_value_changes_nothing() {
    let mut s = store();
    assert_eq!(s.set("notes", "notes.taille", Value::Int(14)), Ok(false));
}

#[test]
fn reset_brings_back_the_initial_value() {
    let mut s = store();
    s.set("notes", "notes.taille", Value::Int(30)).unwrap();
    assert_eq!(s.reset("notes", "notes.taille"), Ok(true));
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(14)));
    assert_eq!(s.reset("fichiers", "notes.taille"), Err(Error::Denied));
}

#[test]
fn subscribers_hear_each_changed_key_once_and_only_what_they_may_read() {
    let mut s = store();
    let notes = s.subscribe("notes", "").unwrap();
    let files = s.subscribe("fichiers", "").unwrap();
    s.set("notes", "notes.taille", Value::Int(10)).unwrap();
    s.set("notes", "notes.taille", Value::Int(11)).unwrap();
    s.set("notes", "notes.retour", Value::Bool(true)).unwrap(); // inchangé
    let mut out = Vec::new();
    s.changes("notes", notes, &mut out).unwrap();
    assert_eq!(out, [("notes.taille", Value::Int(11))]);
    out.clear();
    s.changes("notes", notes, &mut out).unwrap();
    assert!(out.is_empty());
    s.changes("fichiers", files, &mut out).unwrap();
    assert!(out.is_empty(), "fichiers n'a pas le droit de lire notes.*");
    // Un abonnement n'est relevé que par celui qui l'a pris.
    assert_eq!(
        s.changes("fichiers", notes, &mut out),
        Err(Error::UnknownSubscription)
    );
    s.unsubscribe("notes", notes);
    assert_eq!(
        s.changes("notes", notes, &mut out),
        Err(Error::UnknownSubscription)
    );
}

#[test]
fn a_subscription_follows_its_prefix() {
    let mut s = store();
    s.grant("reglages", "", Access::Write).unwrap();
    let sub = s.subscribe("reglages", "fichiers").unwrap();
    s.set("reglages", "notes.taille", Value::Int(10)).unwrap();
    s.set("reglages", "fichiers.caches", Value::Bool(true))
        .unwrap();
    let mut out = Vec::new();
    s.changes("reglages", sub, &mut out).unwrap();
    assert_eq!(out, [("fichiers.caches", Value::Bool(true))]);
}

#[test]
fn subscriptions_and_grants_are_bounded() {
    let mut s = store();
    let mut n = 0;
    while s.subscribe("notes", "").is_ok() {
        n += 1;
        assert!(n <= jaspe_reglages::MAX_SUBSCRIPTIONS);
    }
    assert_eq!(n, jaspe_reglages::MAX_SUBSCRIPTIONS);
    let mut g = 0;
    while s.grant(&format!("app{g}"), "", Access::Read).is_ok() {
        g += 1;
        assert!(g <= jaspe_reglages::MAX_GRANTS);
    }
    assert_eq!(g, jaspe_reglages::MAX_GRANTS);
}

#[test]
fn a_bad_schema_is_refused() {
    static TWICE: Schema = Schema {
        owner: "a",
        keys: &[
            KeyDef {
                id: "a.x",
                kind: Kind::Bool,
                initial: Initial::Bool(true),
                label: label("a", "A"),
                keywords: &[],
            },
            KeyDef {
                id: "a.x",
                kind: Kind::Bool,
                initial: Initial::Bool(true),
                label: label("a", "A"),
                keywords: &[],
            },
        ],
    };
    static OUT: Schema = Schema {
        owner: "a",
        keys: &[KeyDef {
            id: "a.x",
            kind: Kind::Int { min: 0, max: 3 },
            initial: Initial::Int(4),
            label: label("a", "A"),
            keywords: &[],
        }],
    };
    static NAME: Schema = Schema {
        owner: "a",
        keys: &[KeyDef {
            id: "a.X y",
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label("a", "A"),
            keywords: &[],
        }],
    };
    static FOREIGN: Schema = Schema {
        owner: "a",
        keys: &[KeyDef {
            id: "b.x",
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: label("a", "A"),
            keywords: &[],
        }],
    };
    assert_eq!(
        Store::new(&[&TWICE]).err(),
        Some(SchemaError::Duplicate("a.x"))
    );
    assert_eq!(Store::new(&[&OUT]).err(), Some(SchemaError::Initial("a.x")));
    assert_eq!(Store::new(&[&NAME]).err(), Some(SchemaError::Name("a.X y")));
    assert_eq!(
        Store::new(&[&FOREIGN]).err(),
        Some(SchemaError::Owner("b.x"))
    );
}

#[test]
fn search_finds_a_key_by_label_or_keyword_without_case_or_accents() {
    let mut s = store();
    s.grant("reglages", "", Access::Read).unwrap();
    let found: Vec<&str> = s.search("reglages", "POLICE").map(|d| d.id).collect();
    assert_eq!(found, ["notes.taille"]);
    let found: Vec<&str> = s.search("reglages", "masques").map(|d| d.id).collect();
    assert_eq!(found, ["fichiers.caches"]);
    let found: Vec<&str> = s.search("reglages", "thème").map(|d| d.id).collect();
    assert_eq!(found, ["notes.theme"]);
    // Ce qu'on ne peut pas lire ne se trouve pas.
    assert_eq!(s.search("fichiers", "police").count(), 0);
}

#[test]
fn the_file_keeps_what_differs_from_the_schema_and_reads_back() {
    let mut s = store();
    s.set("notes", "notes.taille", Value::Int(31)).unwrap();
    s.set("notes", "notes.theme", Value::Choice("clair".into()))
        .unwrap();
    s.set(
        "notes",
        "notes.signature",
        Value::Text("Élise = moi".into()),
    )
    .unwrap();
    s.set("fichiers", "fichiers.caches", Value::Bool(true))
        .unwrap();
    let bytes = file::encode(&s);
    let text = core::str::from_utf8(&bytes).unwrap();
    assert!(text.starts_with("# reglages 1\n"));
    assert!(
        !text.contains("notes.retour"),
        "valeur du schéma : pas écrite"
    );
    let mut back = store();
    let loaded = file::decode(&mut back, &bytes);
    assert_eq!((loaded.applied, loaded.rejected), (4, 0));
    for key in [
        "notes.taille",
        "notes.theme",
        "notes.signature",
        "notes.retour",
    ] {
        assert_eq!(back.get("notes", key), s.get("notes", key), "{key}");
    }
    assert_eq!(
        back.get("fichiers", "fichiers.caches"),
        Ok(Value::Bool(true))
    );
}

#[test]
fn a_damaged_file_loses_only_its_bad_lines() {
    let mut s = store();
    let text = "# reglages 1\n\
        notes.taille=99\n\
        notes.inconnue=1\n\
        sans-egal\n\
        notes.theme=clair\n\
        notes.retour=peut-etre\n\
        fichiers.caches=true\n";
    let loaded = file::decode(&mut s, text.as_bytes());
    assert_eq!((loaded.applied, loaded.rejected), (2, 4));
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(14)));
    assert_eq!(
        s.get("notes", "notes.theme"),
        Ok(Value::Choice("clair".into()))
    );
    assert_eq!(s.get("fichiers", "fichiers.caches"), Ok(Value::Bool(true)));
}

#[test]
fn a_file_of_another_format_or_too_big_is_ignored_whole() {
    let mut s = store();
    let loaded = file::decode(&mut s, b"# reglages 2\nnotes.taille=20\n");
    assert_eq!((loaded.applied, loaded.rejected), (0, 1));
    let mut big = b"# reglages 1\n".to_vec();
    big.resize(file::MAX_FILE + 1, b'\n');
    let loaded = file::decode(&mut s, &big);
    assert_eq!((loaded.applied, loaded.rejected), (0, 1));
    assert_eq!(s.get("notes", "notes.taille"), Ok(Value::Int(14)));
}

#[test]
fn hostile_files_never_panic_and_keep_values_valid() {
    let mut rng = jaspe_testkit::Rng::from_env(0x5EED_0063);
    let alphabet = b"# reglages1\n=.notes.taille-0123456789truefalsesombreclair\xC3\xA9\x00\xFF";
    for _ in 0..if cfg!(miri) { 40 } else { 2000 } {
        let mut s = store();
        let len = usize::try_from(rng.below(300)).unwrap();
        let mut bytes = b"# reglages 1\n".to_vec();
        for _ in 0..len {
            let i = usize::try_from(rng.below(alphabet.len() as u64)).unwrap();
            bytes.push(alphabet[i]);
        }
        let _ = file::decode(&mut s, &bytes);
        let taille = s.get("notes", "notes.taille").unwrap();
        assert!(matches!(taille, Value::Int(8..=72)));
        // Ce qui est relu se réécrit et se relit à l'identique.
        let again = file::encode(&s);
        let mut t = store();
        let _ = file::decode(&mut t, &again);
        assert_eq!(file::encode(&t), again);
    }
}
