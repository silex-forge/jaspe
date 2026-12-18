//! Les réglages du bureau, du magasin au bureau : le bureau est abonné aux
//! clés `bureau.*` ([`jaspe_reglages::silex`]) et applique chaque
//! changement tout de suite ([`Preference`]), quel que soit celui qui l'a
//! écrit.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use jaspe_desktop::{Layout, Preference, Scale, Setup};
use jaspe_reglages::silex::{
    CLOCK, DESKTOP, DESKTOP_SCHEMA, LAYOUT, SCALE, SCHEMAS, SCHEME, SETTINGS_APP, SUPER_KEY, THEME,
};
use jaspe_reglages::{Access, Client, Local, Service, Settings, Store, Value};
use jaspe_theme::{Scheme, Theme};

/// Le changement que `value` porte pour `key` ; `None` pour une clé que
/// le bureau n'applique pas ou une valeur qu'il ne connaît pas.
pub(crate) fn change(key: &str, value: &Value) -> Option<Preference> {
    match (key, value) {
        (THEME, Value::Choice(id)) => Theme::ALL
            .into_iter()
            .find(|t| t.id() == id)
            .map(Preference::Theme),
        (SCHEME, Value::Choice(id)) => Scheme::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .map(Preference::Scheme),
        (SCALE, Value::Choice(id)) => match id.as_str() {
            "auto" => Some(Preference::Scale(None)),
            "1" => Scale::new(1).map(|s| Preference::Scale(Some(s))),
            "2" => Scale::new(2).map(|s| Preference::Scale(Some(s))),
            "3" => Scale::new(3).map(|s| Preference::Scale(Some(s))),
            _ => None,
        },
        (LAYOUT, Value::Choice(id)) => match id.as_str() {
            "fr" => Some(Preference::Layout(Layout::Fr)),
            "us" => Some(Preference::Layout(Layout::Us)),
            _ => None,
        },
        (CLOCK, Value::Bool(b)) => Some(Preference::Clock(*b)),
        (SUPER_KEY, Value::Bool(b)) => Some(Preference::LauncherKey(*b)),
        _ => None,
    }
}

/// Les valeurs qui disent ce que `setup` choisit déjà.
fn seeds(setup: &Setup) -> [(&'static str, Value); 4] {
    let scale = match setup.look.scale.map(Scale::factor) {
        None => "auto",
        Some(0 | 1) => "1",
        Some(2) => "2",
        Some(_) => "3",
    };
    let layout = match setup.layout {
        Layout::Fr => "fr",
        Layout::Us => "us",
    };
    [
        (THEME, Value::Choice(String::from(setup.look.theme.id()))),
        (SCHEME, Value::Choice(String::from(setup.look.scheme.id()))),
        (SCALE, Value::Choice(String::from(scale))),
        (LAYOUT, Value::Choice(String::from(layout))),
    ]
}

/// Un magasin dans le processus, en mémoire seulement, qui part de ce que
/// la plateforme a choisi : le bureau s'en sert quand la plateforme ne
/// branche pas `reglagesd`, et le dit (`Keeping::Memory`).
pub(crate) fn in_memory(setup: &Setup) -> Rc<RefCell<dyn Settings>> {
    let mut store = match Store::new(&SCHEMAS) {
        Ok(store) => store,
        // Les schémas de Silex sont vérifiés par les essais : impossible.
        Err(_) => return Rc::new(RefCell::new(Client::new(Unreachable))),
    };
    let _ = store.grant(SETTINGS_APP, DESKTOP, Access::Write);
    for (key, value) in seeds(setup) {
        let _ = store.set(DESKTOP, key, value);
    }
    let service = Rc::new(RefCell::new(Service::new(store, None)));
    Rc::new(RefCell::new(Client::new(Local::new(service, DESKTOP))))
}

/// Lien qui ne répond jamais.
struct Unreachable;

impl jaspe_reglages::Link for Unreachable {
    fn call(&mut self, _: &[u8], _: &mut Vec<u8>) -> Result<(), jaspe_reglages::LinkError> {
        Err(jaspe_reglages::LinkError)
    }
}

/// Le bureau abonné : tout relu au premier tour, puis chaque changement ;
/// un service qui ne répond plus est relu en entier quand il revient.
pub(crate) struct Follower {
    settings: Rc<RefCell<dyn Settings>>,
    subscription: Option<u32>,
}

impl Follower {
    pub(crate) fn new(settings: Rc<RefCell<dyn Settings>>) -> Self {
        Self {
            settings,
            subscription: None,
        }
    }

    /// Ce qui a changé depuis le dernier tour.
    pub(crate) fn changes(&mut self, out: &mut Vec<Preference>) {
        // Occupé (une application l'appelle) : au prochain tour.
        let Ok(mut settings) = self.settings.try_borrow_mut() else {
            return;
        };
        let mut changed: Vec<(String, Value)> = Vec::new();
        match self.subscription {
            Some(id) => {
                if settings.changes(id, &mut changed).is_err() {
                    self.subscription = None;
                }
            }
            None => {
                let Ok(id) = settings.subscribe(DESKTOP) else {
                    return;
                };
                self.subscription = Some(id);
                for def in DESKTOP_SCHEMA.keys {
                    if let Ok(value) = settings.get(def.id) {
                        changed.push((String::from(def.id), value));
                    }
                }
            }
        }
        out.extend(changed.iter().filter_map(|(k, v)| change(k, v)));
    }
}

/// Les réglages de la plateforme, ou le magasin en mémoire.
pub(crate) fn or_in_memory(
    settings: Option<Rc<RefCell<dyn Settings>>>,
    setup: &Setup,
) -> Rc<RefCell<dyn Settings>> {
    settings.unwrap_or_else(|| in_memory(setup))
}

/// Pour les essais : un magasin en mémoire neuf, sans graines.
#[cfg(test)]
pub(crate) fn fresh() -> Rc<RefCell<dyn Settings>> {
    let store = Store::new(&SCHEMAS).unwrap_or_else(|_| unreachable!());
    let service = Rc::new(RefCell::new(Service::new(store, None)));
    Rc::new(RefCell::new(Client::new(Local::new(service, DESKTOP))))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use jaspe_desktop::Look;
    use jaspe_geom::Size;
    use jaspe_reglages::Kind;

    /// Chaque choix du schéma du bureau a son sens pour le bureau : un
    /// thème, un schéma, une échelle, une disposition de Jaspe.
    #[test]
    fn every_choice_of_the_desktop_schema_means_something_to_the_desktop() {
        for def in DESKTOP_SCHEMA.keys {
            match def.kind {
                Kind::Choice(choices) => {
                    for c in choices {
                        let v = Value::Choice(String::from(c.id));
                        assert!(change(def.id, &v).is_some(), "{} = {}", def.id, c.id);
                    }
                }
                Kind::Bool => {
                    assert!(change(def.id, &Value::Bool(false)).is_some(), "{}", def.id);
                }
                _ => panic!("type inattendu pour {}", def.id),
            }
        }
        assert_eq!(Theme::ALL.len(), 2);
        assert_eq!(Scheme::ALL.len(), DESKTOP_SCHEMA.keys[1].choices().len());
        assert_eq!(change(THEME, &Value::Choice("rose".into())), None);
        assert_eq!(change("bureau.inconnue", &Value::Bool(true)), None);
    }

    /// Le magasin en mémoire part du choix de la plateforme.
    #[test]
    fn the_memory_store_starts_from_the_platform_choice() {
        let setup = Setup {
            screen: Size::new(800, 600),
            look: Look {
                theme: Theme::Light,
                scheme: Scheme::Onyx,
                scale: Scale::new(2),
                ..Look::default()
            },
            layout: Layout::Us,
            autostart: &[],
        };
        let mut follower = Follower::new(in_memory(&setup));
        let mut out = Vec::new();
        follower.changes(&mut out);
        assert!(out.contains(&Preference::Theme(Theme::Light)));
        assert!(out.contains(&Preference::Scheme(Scheme::Onyx)));
        assert!(out.contains(&Preference::Scale(Scale::new(2))));
        assert!(out.contains(&Preference::Layout(Layout::Us)));
        assert!(out.contains(&Preference::Clock(true)));
        out.clear();
        follower.changes(&mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    /// Ce que Réglages écrit, le bureau l'apprend au tour suivant.
    #[test]
    fn the_follower_hears_what_is_written() {
        let settings = fresh();
        let mut follower = Follower::new(Rc::clone(&settings));
        let mut out = Vec::new();
        follower.changes(&mut out);
        out.clear();
        settings
            .borrow_mut()
            .set(CLOCK, &Value::Bool(false))
            .unwrap();
        follower.changes(&mut out);
        assert_eq!(out, [Preference::Clock(false)]);
    }

    /// Lien coupé : rien n'est appliqué, et la session continue.
    #[test]
    fn a_cut_link_changes_nothing() {
        let settings: Rc<RefCell<dyn Settings>> = Rc::new(RefCell::new(Client::new(Unreachable)));
        let mut follower = Follower::new(settings);
        let mut out = Vec::new();
        follower.changes(&mut out);
        assert!(out.is_empty());
    }
}
