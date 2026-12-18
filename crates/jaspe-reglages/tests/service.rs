//! Le service `reglagesd`, vu par ses clients : protocole, persistance,
//! repli en mémoire.

use std::cell::RefCell;
use std::rc::Rc;

use jaspe_reglages::wire::{self, Request};
use jaspe_reglages::{
    Access, Backend, BackendError, Client, Error, Initial, Keeping, KeyDef, Kind, Label, Link,
    LinkError, Schema, Service, Settings, Store, Value,
};

static DESK: Schema = Schema {
    owner: "bureau",
    keys: &[
        KeyDef {
            id: "bureau.horloge",
            kind: Kind::Bool,
            initial: Initial::Bool(true),
            label: Label {
                key: "horloge",
                fr: "Heure",
            },
            keywords: &[],
        },
        KeyDef {
            id: "bureau.nom",
            kind: Kind::Text { max: 200 },
            initial: Initial::Text("Silex"),
            label: Label {
                key: "nom",
                fr: "Nom",
            },
            keywords: &[],
        },
    ],
};

/// Disque d'essai : ce qui est écrit, et s'il refuse.
#[derive(Default)]
struct Disk {
    bytes: Option<Vec<u8>>,
    broken_read: bool,
    broken_write: bool,
    writes: usize,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Disk>>);

impl Backend for Shared {
    fn load(&mut self) -> Result<Option<Vec<u8>>, BackendError> {
        let d = self.0.borrow();
        if d.broken_read {
            return Err(BackendError);
        }
        Ok(d.bytes.clone())
    }
    fn save(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        let mut d = self.0.borrow_mut();
        if d.broken_write {
            return Err(BackendError);
        }
        d.writes += 1;
        d.bytes = Some(bytes.to_vec());
        Ok(())
    }
}

fn store() -> Store {
    let mut s = Store::new(&[&DESK]).unwrap();
    s.grant("reglages", "bureau", Access::Write).unwrap();
    s
}

/// Un client relié au service dans le même fil, sous l'identité `app`.
struct Direct {
    service: Rc<RefCell<Service>>,
    app: &'static str,
}

impl Link for Direct {
    fn call(&mut self, request: &[u8], reply: &mut Vec<u8>) -> Result<(), LinkError> {
        assert!(request.len() <= wire::MAX_MESSAGE);
        self.service.borrow_mut().handle(self.app, request, reply);
        assert!(reply.len() <= wire::MAX_MESSAGE);
        Ok(())
    }
}

fn client(service: &Rc<RefCell<Service>>, app: &'static str) -> Client<Direct> {
    Client::new(Direct {
        service: Rc::clone(service),
        app,
    })
}

#[test]
fn without_a_disk_the_service_keeps_in_memory_and_says_so() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut c = client(&service, "reglages");
    assert_eq!(c.keeping(), Ok(Keeping::Memory));
    c.set("bureau.horloge", &Value::Bool(false)).unwrap();
    assert_eq!(c.get("bureau.horloge"), Ok(Value::Bool(false)));
}

#[test]
fn with_a_disk_each_change_is_written_and_read_back_at_start() {
    let disk = Shared::default();
    let service = Rc::new(RefCell::new(Service::new(
        store(),
        Some(Box::new(disk.clone())),
    )));
    let mut c = client(&service, "reglages");
    assert_eq!(c.keeping(), Ok(Keeping::Disk));
    c.set("bureau.nom", &Value::Text("Atelier".into())).unwrap();
    c.set("bureau.nom", &Value::Text("Atelier".into())).unwrap();
    assert_eq!(
        disk.0.borrow().writes,
        1,
        "une valeur inchangée n'écrit rien"
    );
    // Redémarrage : un service neuf relit le disque.
    let again = Rc::new(RefCell::new(Service::new(store(), Some(Box::new(disk)))));
    let mut c = client(&again, "bureau");
    assert_eq!(c.get("bureau.nom"), Ok(Value::Text("Atelier".into())));
}

#[test]
fn a_disk_that_refuses_to_write_leaves_the_value_in_memory_and_says_so() {
    let disk = Shared::default();
    let service = Rc::new(RefCell::new(Service::new(
        store(),
        Some(Box::new(disk.clone())),
    )));
    disk.0.borrow_mut().broken_write = true;
    let mut c = client(&service, "reglages");
    c.set("bureau.horloge", &Value::Bool(false)).unwrap();
    assert_eq!(c.get("bureau.horloge"), Ok(Value::Bool(false)));
    assert_eq!(c.keeping(), Ok(Keeping::DiskFailed));
}

#[test]
fn an_unreadable_disk_starts_in_memory_without_overwriting_it() {
    let disk = Shared::default();
    disk.0.borrow_mut().bytes = Some(b"# reglages 1\nbureau.horloge=false\n".to_vec());
    disk.0.borrow_mut().broken_read = true;
    let service = Rc::new(RefCell::new(Service::new(
        store(),
        Some(Box::new(disk.clone())),
    )));
    let mut c = client(&service, "reglages");
    assert_eq!(c.keeping(), Ok(Keeping::DiskFailed));
    c.set("bureau.nom", &Value::Text("x".into())).unwrap();
    assert_eq!(
        disk.0.borrow().writes,
        0,
        "le fichier illisible reste tel quel"
    );
}

#[test]
fn rights_are_those_of_the_caller_seen_by_the_service() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut intruder = client(&service, "notes");
    assert_eq!(intruder.get("bureau.horloge"), Err(Error::Denied));
    assert_eq!(
        intruder.set("bureau.horloge", &Value::Bool(false)),
        Err(Error::Denied)
    );
    assert_eq!(intruder.subscribe("bureau").and(Ok(())), Ok(()));
}

#[test]
fn the_desktop_hears_what_the_settings_application_changed() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut desk = client(&service, "bureau");
    let mut settings = client(&service, "reglages");
    let sub = desk.subscribe("bureau").unwrap();
    settings.set("bureau.horloge", &Value::Bool(false)).unwrap();
    settings
        .set("bureau.nom", &Value::Text("é".repeat(100)))
        .unwrap();
    let mut out = Vec::new();
    desk.changes(sub, &mut out).unwrap();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        out,
        [
            ("bureau.horloge".to_string(), Value::Bool(false)),
            ("bureau.nom".to_string(), Value::Text("é".repeat(100))),
        ]
    );
    out.clear();
    desk.changes(sub, &mut out).unwrap();
    assert!(out.is_empty());
}

#[test]
fn reset_goes_through_the_service() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut c = client(&service, "reglages");
    c.set("bureau.horloge", &Value::Bool(false)).unwrap();
    c.reset("bureau.horloge").unwrap();
    assert_eq!(c.get("bureau.horloge"), Ok(Value::Bool(true)));
}

#[test]
fn requests_round_trip_through_bytes() {
    let requests = [
        Request::Get("bureau.nom"),
        Request::Set("bureau.nom", Value::Text("Atelier".into())),
        Request::Set("a.b", Value::Int(-42)),
        Request::Set("a.b", Value::Bool(true)),
        Request::Set("a.b", Value::Choice("clair".into())),
        Request::Reset("bureau.nom"),
        Request::Subscribe(""),
        Request::Unsubscribe(7),
        Request::Changes(3),
        Request::Status,
    ];
    for request in requests {
        let mut bytes = Vec::new();
        request.encode(&mut bytes).unwrap();
        assert!(bytes.len() <= wire::MAX_MESSAGE);
        assert_eq!(Request::decode(&bytes), Some(request));
    }
    let long = "k".repeat(300);
    assert!(Request::Get(&long).encode(&mut Vec::new()).is_err());
}

#[test]
fn hostile_requests_are_answered_malformed_without_panic() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut rng = jaspe_testkit::Rng::from_env(0x5EED_0064);
    let mut reply = Vec::new();
    for _ in 0..if cfg!(miri) { 60 } else { 5000 } {
        let len = usize::try_from(rng.below(wire::MAX_MESSAGE as u64 + 40)).unwrap();
        let bytes: Vec<u8> = (0..len)
            .map(|_| u8::try_from(rng.below(256)).unwrap())
            .collect();
        reply.clear();
        service.borrow_mut().handle("reglages", &bytes, &mut reply);
        assert!(!reply.is_empty() && reply.len() <= wire::MAX_MESSAGE);
    }
    let mut c = client(&service, "reglages");
    assert!(matches!(c.get("bureau.horloge"), Ok(Value::Bool(_))));
}

#[test]
fn many_changes_come_in_several_replies() {
    static WIDE: Schema = Schema {
        owner: "bureau",
        keys: &[
            KeyDef {
                id: "bureau.a",
                kind: Kind::Text { max: 200 },
                initial: Initial::Text(""),
                label: Label { key: "a", fr: "A" },
                keywords: &[],
            },
            KeyDef {
                id: "bureau.b",
                kind: Kind::Text { max: 200 },
                initial: Initial::Text(""),
                label: Label { key: "b", fr: "B" },
                keywords: &[],
            },
            KeyDef {
                id: "bureau.c",
                kind: Kind::Text { max: 200 },
                initial: Initial::Text(""),
                label: Label { key: "c", fr: "C" },
                keywords: &[],
            },
        ],
    };
    let store = Store::new(&[&WIDE]).unwrap();
    let service = Rc::new(RefCell::new(Service::new(store, None)));
    let mut c = client(&service, "bureau");
    let sub = c.subscribe("").unwrap();
    for key in ["bureau.a", "bureau.b", "bureau.c"] {
        c.set(key, &Value::Text("x".repeat(200))).unwrap();
    }
    let mut out = Vec::new();
    c.changes(sub, &mut out).unwrap();
    assert_eq!(
        out.len(),
        3,
        "le client relève jusqu'à ce que tout soit dit"
    );
}

/// Lien coupé : le client le dit, sans paniquer.
struct Cut;

impl Link for Cut {
    fn call(&mut self, _request: &[u8], _reply: &mut Vec<u8>) -> Result<(), LinkError> {
        Err(LinkError)
    }
}

#[test]
fn a_cut_link_is_an_error_not_a_panic() {
    let mut c = Client::new(Cut);
    assert_eq!(c.get("bureau.horloge"), Err(Error::Link));
    assert_eq!(c.keeping(), Err(Error::Link));
}

#[test]
fn leftovers_of_a_closed_subscription_never_reach_the_next_holder_of_its_number() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut first = client(&service, "bureau");
    let sub = first.subscribe("").unwrap();
    first
        .set("bureau.nom", &Value::Text("x".repeat(200)))
        .unwrap();
    first.set("bureau.horloge", &Value::Bool(false)).unwrap();
    // Un relevé partiel, à la main : une réponse, puis la fermeture.
    let mut reply = Vec::new();
    let mut ask = Vec::new();
    Request::Changes(sub).encode(&mut ask).unwrap();
    service.borrow_mut().handle("bureau", &ask, &mut reply);
    // Un autre ne ferme pas l'abonnement d'autrui.
    let mut other = client(&service, "reglages");
    let mut out = Vec::new();
    other.subscribe("").unwrap();
    first.changes(sub, &mut out).unwrap();
    out.clear();
    first.set("bureau.horloge", &Value::Bool(true)).unwrap();
    first
        .set("bureau.nom", &Value::Text("y".repeat(200)))
        .unwrap();
    service.borrow_mut().handle("bureau", &ask, &mut reply);
    let mut close = Vec::new();
    Request::Unsubscribe(sub).encode(&mut close).unwrap();
    service.borrow_mut().handle("reglages", &close, &mut reply);
    assert!(service.borrow().store().subscribed("bureau", sub));
    service.borrow_mut().handle("bureau", &close, &mut reply);
    let mut next = client(&service, "reglages");
    let again = next.subscribe("").unwrap();
    assert_eq!(again, sub, "le numéro est repris");
    next.changes(again, &mut out).unwrap();
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn a_local_link_speaks_for_its_application() {
    let service = Rc::new(RefCell::new(Service::new(store(), None)));
    let mut desk = Client::new(jaspe_reglages::Local::new(Rc::clone(&service), "bureau"));
    let mut notes = Client::new(jaspe_reglages::Local::new(service, "notes"));
    desk.set("bureau.horloge", &Value::Bool(false)).unwrap();
    assert_eq!(notes.get("bureau.horloge"), Err(Error::Denied));
}
