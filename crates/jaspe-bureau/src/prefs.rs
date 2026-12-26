//! Les réglages du bureau, du magasin au bureau : le bureau est abonné aux
//! clés `bureau.*` ([`jaspe_reglages::silex`]) et applique chaque
//! changement tout de suite ([`Preference`]), quel que soit celui qui l'a
//! écrit.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use jaspe_desktop::{Layout, Mouse, Preference, Scale, Setup};
use jaspe_reglages::silex::{
    ACCELERATION, CLOCK, DESKTOP, DESKTOP_SCHEMA, DOUBLE_CLICK, LAYOUT, LEFT_HANDED,
    POINTER_ACCELERATION, POINTER_SPEED, SCALE, SCHEMAS, SCHEME, SCROLL_DIRECTION, SCROLL_LINES,
    SETTINGS_APP, SUPER_KEY, THEME,
};
use jaspe_reglages::{Access, Client, Keeping, Local, Service, Settings, Store, Value};
use jaspe_theme::{Scheme, Theme};

use crate::guide::Level;
use crate::terminal::Options;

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
        (POINTER_SPEED, Value::Int(v)) => u16::try_from(*v).ok().map(Preference::PointerSpeed),
        (POINTER_ACCELERATION, Value::Bool(b)) => Some(Preference::PointerAcceleration(*b)),
        (SCROLL_DIRECTION, Value::Choice(id)) => match id.as_str() {
            "classique" => Some(Preference::NaturalScroll(false)),
            "naturel" => Some(Preference::NaturalScroll(true)),
            _ => None,
        },
        (SCROLL_LINES, Value::Int(v)) => u8::try_from(*v).ok().map(Preference::ScrollLines),
        (LEFT_HANDED, Value::Bool(b)) => Some(Preference::LeftHanded(*b)),
        _ => None,
    }
}

/// Le délai de double-clic (ms ; `None` : sans limite) que `value` porte
/// pour `key`. Les fenêtres l'appliquent, pas la session.
fn double_click(key: &str, value: &Value) -> Option<Option<u64>> {
    match (key, value) {
        (DOUBLE_CLICK, Value::Choice(id)) => match id.as_str() {
            "libre" => Some(None),
            "long" => Some(Some(800)),
            "moyen" => Some(Some(500)),
            "court" => Some(Some(300)),
            _ => None,
        },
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
    /// Le délai de double-clic, partagé avec les fenêtres.
    pub(crate) double_click: Rc<Cell<Option<u64>>>,
    /// Une échelle à l'essai dans « Réglages » : appliquée, pas enregistrée.
    pub(crate) preview: Rc<Cell<Option<Preference>>>,
    /// Le bureau n'a pas pu prendre une échelle, faute de mémoire.
    pub(crate) refused: Rc<Cell<bool>>,
    /// L'essai déjà appliqué.
    previewed: Option<Preference>,
    /// La dernière échelle enregistrée connue : elle revient après un essai,
    /// que le magasin réponde ou non.
    scale: Option<Preference>,
    /// Lignes par cran de molette, partagées avec les terminaux.
    pub(crate) lines: Rc<Cell<u8>>,
    /// Les réglages du Terminal, partagés avec ses fenêtres.
    pub(crate) terminal: Rc<Cell<Options>>,
    /// Le niveau de maîtrise, partagé avec Réglages et les aides.
    pub(crate) level: Rc<Cell<Level>>,
    /// Avance à chaque changement du magasin, d'où qu'il vienne : « Réglages »
    /// ouvert relit alors ce qu'il montre.
    pub(crate) revision: Rc<Cell<u32>>,
    /// La carte graphique dessine-t-elle ? Lu dans le magasin **une fois**, au
    /// premier tour ; ensuite, seul l'interrupteur de Réglages le change.
    pub(crate) accelerated: Rc<Cell<bool>>,
    /// Cette lecture a échoué : éteint, et « Réglages » le dit.
    pub(crate) unread: Rc<Cell<bool>>,
    /// Ce que le bureau en a appris ; `None` : le magasin reste à lire.
    told: Option<bool>,
}

impl Follower {
    pub(crate) fn new(settings: Rc<RefCell<dyn Settings>>) -> Self {
        Self {
            settings,
            subscription: None,
            double_click: Rc::default(),
            preview: Rc::default(),
            refused: Rc::default(),
            previewed: None,
            scale: None,
            lines: Rc::new(Cell::new(Mouse::default().lines)),
            terminal: Rc::default(),
            level: Rc::default(),
            revision: Rc::default(),
            accelerated: Rc::default(),
            unread: Rc::default(),
            told: None,
        }
    }

    /// Ce qui a changé depuis le dernier tour.
    pub(crate) fn changes(&mut self, out: &mut Vec<Preference>) {
        self.stored(out);
        let scale = |p: &&Preference| matches!(p, Preference::Scale(_));
        let stored = out.iter().rfind(scale).copied();
        self.scale = stored.or(self.scale);
        // L'essai passe après l'enregistrée, qui revient quand il finit.
        let preview = self.preview.get();
        if preview != self.previewed || (preview.is_some() && stored.is_some()) {
            out.extend(preview.or(self.scale));
        }
        self.previewed = preview;
        if self.told.is_none() {
            let read = self.read_acceleration();
            self.unread.set(read.is_none());
            self.accelerated.set(read == Some(true));
        }
        let on = self.accelerated.get();
        if on != self.told.replace(on).unwrap_or(false) {
            out.push(Preference::Accelerated(on));
        }
    }

    /// Le dessin accéléré, tel qu'il est gardé ; `None` : pas pu être lu là où
    /// il l'est.
    fn read_acceleration(&self) -> Option<bool> {
        let mut settings = self.settings.try_borrow_mut().ok()?;
        match (settings.keeping(), settings.get(ACCELERATION)) {
            (Ok(Keeping::Disk | Keeping::Memory), Ok(Value::Bool(on))) => Some(on),
            _ => None,
        }
    }

    /// Ce que le magasin a changé.
    fn stored(&mut self, out: &mut Vec<Preference>) {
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
                // Le dessin accéléré a sa propre lecture, la seule.
                for def in DESKTOP_SCHEMA.keys.iter().filter(|d| d.id != ACCELERATION) {
                    if let Ok(value) = settings.get(def.id) {
                        changed.push((String::from(def.id), value));
                    }
                }
            }
        }
        if !changed.is_empty() {
            self.revision.set(self.revision.get().wrapping_add(1));
        }
        let mut terminal = self.terminal.get();
        for (k, v) in &changed {
            terminal.set(k, v);
            if let Some(level) = Level::of(k, v) {
                self.level.set(level);
            }
            if let Some(within) = double_click(k, v) {
                self.double_click.set(within);
            }
        }
        self.terminal.set(terminal);
        out.extend(changed.iter().filter_map(|(k, v)| change(k, v)));
        for p in &*out {
            if let Preference::ScrollLines(lines) = p {
                self.lines.set(*lines);
            }
        }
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
    use jaspe_reglages::silex::{LEVEL, TERMINAL, TERMINAL_BLINK, TERMINAL_SIZE};

    /// Chaque choix du schéma du bureau a son sens pour le bureau : un
    /// thème, un schéma, une échelle, une disposition de Jaspe.
    #[test]
    fn every_choice_of_the_desktop_schema_means_something_to_the_desktop() {
        // Celles du Terminal, le niveau et le rendu accéléré ont leur essai
        // (`terminal/options.rs`, `guide.rs`, plus bas).
        let keys = DESKTOP_SCHEMA.keys.iter();
        let apart = [LEVEL, ACCELERATION];
        for def in keys.filter(|d| !apart.contains(&d.id) && !TERMINAL.contains(&d.id)) {
            match def.kind {
                Kind::Choice(choices) => {
                    for c in choices {
                        let v = Value::Choice(String::from(c.id));
                        assert!(
                            change(def.id, &v).is_some() || double_click(def.id, &v).is_some(),
                            "{} = {}",
                            def.id,
                            c.id
                        );
                    }
                }
                Kind::Bool => {
                    assert!(change(def.id, &Value::Bool(false)).is_some(), "{}", def.id);
                }
                Kind::Int { min, max } => {
                    for v in [min, max] {
                        assert!(change(def.id, &Value::Int(v)).is_some(), "{}", def.id);
                    }
                }
                Kind::Text { .. } => panic!("type inattendu pour {}", def.id),
            }
        }
        assert_eq!(Theme::ALL.len(), 2);
        let schemes = crate::guide::key(SCHEME).unwrap().choices();
        assert_eq!(Scheme::ALL.len(), schemes.len());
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

    /// Tant que rien n'est réglé, la souris se comporte comme avant les
    /// réglages ; les bornes du schéma sont celles que le bureau applique.
    #[test]
    fn the_initial_mouse_is_the_one_of_the_desktop() {
        use jaspe_desktop::Mouse;
        let mut follower = Follower::new(fresh());
        let mut out = Vec::new();
        follower.changes(&mut out);
        let m = Mouse::default();
        for p in [
            Preference::PointerSpeed(m.speed),
            Preference::PointerAcceleration(m.acceleration),
            Preference::NaturalScroll(m.natural),
            Preference::ScrollLines(m.lines),
            Preference::LeftHanded(m.left_handed),
        ] {
            assert!(out.contains(&p), "{p:?}");
        }
        assert_eq!(follower.double_click.get(), None, "sans limite");
        for def in DESKTOP_SCHEMA.keys {
            let (min, max) = match def.id {
                POINTER_SPEED => (Mouse::SPEEDS.0.into(), Mouse::SPEEDS.1.into()),
                SCROLL_LINES => (Mouse::LINES.0.into(), Mouse::LINES.1.into()),
                _ => continue,
            };
            assert_eq!(def.kind, Kind::Int { min, max });
        }
    }

    /// Une échelle à l'essai l'emporte sur l'enregistrée, qui revient dès
    /// que l'essai finit ; le magasin n'en sait rien.
    #[test]
    fn a_previewed_scale_is_applied_and_never_stored() {
        let settings = fresh();
        let mut follower = Follower::new(Rc::clone(&settings));
        let turn = |follower: &mut Follower| {
            let mut out = Vec::new();
            follower.changes(&mut out);
            out.retain(|p| matches!(p, Preference::Scale(_)));
            out
        };
        let scale = |n| Preference::Scale(Scale::new(n));
        assert_eq!(turn(&mut follower), [Preference::Scale(None)]);
        follower.preview.set(Some(scale(2)));
        assert_eq!(turn(&mut follower), [scale(2)]);
        assert_eq!(turn(&mut follower), []);
        let set = |id: &str| {
            let value = Value::Choice(id.into());
            settings.borrow_mut().set(SCALE, &value).unwrap();
        };
        set("3");
        assert_eq!(turn(&mut follower).last(), Some(&scale(2)));
        follower.preview.set(None);
        assert_eq!(turn(&mut follower), [scale(3)]);
        assert_eq!(turn(&mut follower), []);
        // Gardée : enregistrée, puis l'essai finit.
        follower.preview.set(Some(scale(1)));
        turn(&mut follower);
        set("1");
        follower.preview.set(None);
        assert_eq!(turn(&mut follower).last(), Some(&scale(1)));
    }

    /// L'essai finit même si le magasin ne répond plus : l'échelle d'avant,
    /// retenue ici, revient au même tour.
    #[test]
    fn a_silent_store_does_not_delay_the_end_of_a_preview() {
        let mut follower = Follower::new(fresh());
        let mut out = Vec::new();
        follower.changes(&mut out);
        let scale = |n| Preference::Scale(Scale::new(n));
        follower.preview.set(Some(scale(2)));
        follower.changes(&mut out);
        assert_eq!(out.last(), Some(&scale(2)));
        follower.settings = Rc::new(RefCell::new(Client::new(Unreachable)));
        follower.preview.set(None);
        out.clear();
        follower.changes(&mut out);
        assert_eq!(out, [Preference::Scale(None)]);
    }

    /// Le dessin accéléré est lu une fois, au premier tour : illisible, il est
    /// éteint et c'est dit. Ensuite le magasin peut changer, tomber, revenir :
    /// seul l'interrupteur décide.
    #[test]
    fn the_acceleration_is_read_once() {
        struct Flaky(Rc<RefCell<dyn Settings>>, Keeping, bool, u32);
        impl Settings for Flaky {
            fn get(&mut self, key: &str) -> Result<Value, jaspe_reglages::Error> {
                self.3 += u32::from(key == ACCELERATION);
                if self.2 {
                    return Err(jaspe_reglages::Error::Link);
                }
                self.0.borrow_mut().get(key)
            }
            fn set(&mut self, key: &str, value: &Value) -> Result<(), jaspe_reglages::Error> {
                self.0.borrow_mut().set(key, value)
            }
            fn reset(&mut self, key: &str) -> Result<(), jaspe_reglages::Error> {
                self.0.borrow_mut().reset(key)
            }
            fn subscribe(&mut self, prefix: &str) -> Result<u32, jaspe_reglages::Error> {
                self.0.borrow_mut().subscribe(prefix)
            }
            fn changes(
                &mut self,
                id: u32,
                out: &mut Vec<(String, Value)>,
            ) -> Result<(), jaspe_reglages::Error> {
                self.0.borrow_mut().changes(id, out)
            }
            fn keeping(&mut self) -> Result<Keeping, jaspe_reglages::Error> {
                Ok(self.1)
            }
        }
        let turn = |follower: &mut Follower| {
            let mut out = Vec::new();
            follower.changes(&mut out);
            out.retain(|p| matches!(p, Preference::Accelerated(_)));
            (out.first().copied(), follower.unread.get())
        };
        let (on, off) = (
            Some(Preference::Accelerated(true)),
            Some(Preference::Accelerated(false)),
        );
        for (keeping, mute, busy, starts) in [
            (Keeping::Disk, false, false, true),
            (Keeping::Memory, false, false, true),
            (Keeping::DiskFailed, false, false, false),
            (Keeping::Disk, true, false, false),
            (Keeping::Disk, false, true, false),
        ] {
            let inner = fresh();
            let set = |on| {
                let value = Value::Bool(on);
                inner.borrow_mut().set(ACCELERATION, &value).unwrap();
            };
            set(true);
            let flaky = Rc::new(RefCell::new(Flaky(Rc::clone(&inner), keeping, mute, 0)));
            let mut follower = Follower::new(flaky.clone());
            let held = busy.then(|| flaky.borrow_mut());
            let first = turn(&mut follower);
            assert_eq!(first, (on.filter(|_| starts), !starts), "{keeping:?}");
            drop(held);
            let reads = flaky.borrow().3;
            assert_eq!(reads, u32::from(!busy), "une seule lecture");
            // Le magasin change, revient ou tombe : rien ne bouge.
            *flaky.borrow_mut() = Flaky(Rc::clone(&inner), Keeping::Disk, false, 0);
            for value in [false, true] {
                set(value);
                assert_eq!(turn(&mut follower), (None, !starts));
            }
            assert_eq!(flaky.borrow().3, 0, "plus aucune");
            // L'interrupteur.
            follower.accelerated.set(!starts);
            let want = if starts { off } else { on };
            assert_eq!(turn(&mut follower).0, want);
            assert_eq!(turn(&mut follower).0, None);
        }
        // Au départ, personne n'a choisi : éteint, et rien à dire.
        assert_eq!(turn(&mut Follower::new(fresh())), (None, false));
    }

    /// Le délai de double-clic va aux fenêtres, dès le tour suivant.
    #[test]
    fn the_double_click_delay_reaches_the_windows() {
        let settings = fresh();
        let mut follower = Follower::new(Rc::clone(&settings));
        let shared = Rc::clone(&follower.double_click);
        follower.changes(&mut Vec::new());
        settings
            .borrow_mut()
            .set(DOUBLE_CLICK, &Value::Choice("court".into()))
            .unwrap();
        follower.changes(&mut Vec::new());
        assert_eq!(shared.get(), Some(300));
    }

    /// Les réglages du Terminal vont à ses fenêtres dès le tour suivant ;
    /// le bureau n'en applique aucun lui-même.
    #[test]
    fn the_terminal_settings_reach_its_windows() {
        let settings = fresh();
        let mut follower = Follower::new(Rc::clone(&settings));
        let shared = Rc::clone(&follower.terminal);
        follower.changes(&mut Vec::new());
        assert_eq!(shared.get(), Options::default());
        let set = |key: &str, value| settings.borrow_mut().set(key, &value).unwrap();
        set(TERMINAL_SIZE, Value::Int(18));
        set(TERMINAL_BLINK, Value::Bool(true));
        let mut out = Vec::new();
        follower.changes(&mut out);
        assert_eq!((shared.get().size, shared.get().blink), (18, true));
        assert!(out.is_empty(), "{out:?}");
    }

    /// Le niveau va aux fenêtres, novice au départ.
    #[test]
    fn the_level_reaches_the_windows() {
        let settings = fresh();
        let mut follower = Follower::new(Rc::clone(&settings));
        let shared = Rc::clone(&follower.level);
        let mut out = Vec::new();
        follower.changes(&mut out);
        assert_eq!(shared.get(), Level::Novice);
        out.clear();
        let expert = Value::Choice("expert".into());
        settings.borrow_mut().set(LEVEL, &expert).unwrap();
        follower.changes(&mut out);
        assert_eq!(shared.get(), Level::Expert);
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
