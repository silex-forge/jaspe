//! L'explorateur au niveau d'usage d'un gestionnaire de fichiers : copier,
//! couper, coller, l'historique, les fichiers cachés, les refus du
//! service (quota, lecture seule), et l'écran au pixel près en 1360 × 768
//! et en 2560 × 1600 à l'échelle 2, en clair et en sombre.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::MemoryFiles;
use jaspe_bureau::{FILES, FileKind, Files, FilesError, Meta, Scale, Services};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const CTRL: u8 = 0xE0;
const ALT: u8 = 0xE2;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const BACKSPACE: u8 = 0x2A;
const HOME: u8 = 0x4A;
const END: u8 = 0x4D;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;
const C: u8 = 0x06;
const H: u8 = 0x0B;
const N: u8 = 0x11;
const V: u8 = 0x19;
const X: u8 = 0x1B;

type Shared = Rc<RefCell<dyn Files>>;

fn memory() -> Rc<RefCell<MemoryFiles>> {
    let mut fs = MemoryFiles::sample();
    fs.create_dir(".cache").unwrap();
    fs.write(".profil", b"cache\n").unwrap();
    Rc::new(RefCell::new(fs))
}

fn desk(
    files: Shared,
    screen: Size,
    scale: u8,
    theme: Theme,
) -> (jaspe_bureau::Session<'static, 'static>, Bench) {
    let mut setup = setup_for(screen, theme);
    setup.look.scale = Scale::new(scale);
    setup.autostart = &[FILES];
    let session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            ..Services::default()
        },
    )
    .unwrap();
    assert_eq!(session.windows(), 1);
    (session, Bench::dense(screen, Scale::new(scale)))
}

fn small(files: Shared) -> (jaspe_bureau::Session<'static, 'static>, Bench) {
    desk(files, Size::new(800, 600), 1, Theme::Dark)
}

fn stat(fs: &Rc<RefCell<MemoryFiles>>, path: &str) -> Result<Meta, FilesError> {
    fs.borrow_mut().stat(path)
}

fn content(fs: &Rc<RefCell<MemoryFiles>>, path: &str) -> Vec<u8> {
    let mut buf = vec![0u8; 4096];
    let n = fs.borrow_mut().read(path, 0, &mut buf).unwrap();
    buf.truncate(n);
    buf
}

/// Ctrl+C puis Ctrl+V dans le même dossier : une copie à côté, au nom
/// numéroté, et la source reste ; Ctrl+C d'un dossier et Ctrl+V ailleurs
/// copie tout ce qu'il contient.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, ops::tests parcourt les copies, les noms de copie et l'historique"
)]
fn copy_and_paste_make_a_copy_beside_or_elsewhere() {
    let fs = memory();
    let (mut session, mut bench) = small(fs.clone());
    // Entrées montrées (cachées retirées) : documents, images, journal.log, …
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.chord(&[CTRL], C);
    bench.chord(&[CTRL], V);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "journal (copie).log"),
        content(&fs, "journal.log")
    );
    assert_eq!(
        content(&fs, "journal (copie 2).log"),
        content(&fs, "journal.log")
    );
    assert!(stat(&fs, "journal.log").is_ok());

    // Un dossier : copié en entier dans un autre dossier.
    bench.tap(HOME);
    bench.chord(&[CTRL], C);
    bench.tap(DOWN);
    bench.tap(ENTER);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "images/documents/courses.txt"),
        content(&fs, "documents/courses.txt")
    );
    assert_eq!(
        stat(&fs, "images/documents").map(|m| m.kind),
        Ok(FileKind::Dir)
    );
    // Coller un dossier dans lui-même est refusé : rien ne se crée.
    bench.tap(ESCAPE);
    bench.tap(HOME);
    bench.chord(&[CTRL], C);
    bench.tap(ENTER);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert_eq!(
        stat(&fs, "images/documents/documents"),
        Err(FilesError::NotFound)
    );
    assert_eq!(session.windows(), 1);
}

/// Ctrl+X puis Ctrl+V déplace : la source disparaît, le contenu suit ; un
/// nom déjà pris à l'arrivée n'est jamais écrasé.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, ops::tests parcourt les copies, les noms de copie et l'historique"
)]
fn cut_and_paste_move_without_overwriting() {
    let fs = memory();
    let (mut session, mut bench) = small(fs.clone());
    let text = content(&fs, "journal.log");
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.chord(&[CTRL], X);
    bench.tap(HOME);
    bench.tap(ENTER);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert_eq!(stat(&fs, "journal.log"), Err(FilesError::NotFound));
    assert_eq!(content(&fs, "documents/journal.log"), text);

    // Un autre « journal.log » prend la place : le déplacement le refuse.
    fs.borrow_mut().write("journal.log", b"autre").unwrap();
    bench.tap(BACKSPACE);
    bench.tap(HOME);
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.chord(&[CTRL], X);
    bench.tap(HOME);
    bench.tap(ENTER);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "journal.log"), b"autre");
    assert_eq!(content(&fs, "documents/journal.log"), text);
}

/// Alt+← revient au dossier d'avant (son choix retrouvé), Alt+→ y repart ;
/// un nouveau chemin efface le « suivant ».
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, ops::tests parcourt les copies, les noms de copie et l'historique"
)]
fn alt_arrows_walk_the_history() {
    let fs = memory();
    let (mut session, mut bench) = small(fs.clone());
    bench.tap(ENTER); // documents
    bench.chord(&[ALT], LEFT); // racine
    bench.chord(&[CTRL], N);
    bench.type_text("a.txt");
    bench.tap(ENTER);
    bench.chord(&[ALT], RIGHT); // documents
    bench.chord(&[CTRL], N);
    bench.type_text("b.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "a.txt").is_ok());
    assert!(stat(&fs, "documents/b.txt").is_ok());
    assert!(stat(&fs, "b.txt").is_err());
    // Rien avant la racine, rien après le dernier : sans effet, sans refus.
    bench.chord(&[ALT], RIGHT);
    bench.chord(&[ALT], LEFT);
    bench.chord(&[ALT], LEFT);
    bench.chord(&[CTRL], N);
    bench.type_text("c.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "c.txt").is_ok());
    // Alt+↑ remonte comme Retour arrière.
    bench.tap(HOME);
    bench.tap(ENTER);
    bench.chord(&[ALT], UP);
    bench.chord(&[CTRL], N);
    bench.type_text("d.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "d.txt").is_ok());
    // Précédent depuis un dossier ouvert à la main revient où l'on était.
    bench.tap(HOME);
    bench.tap(ENTER);
    bench.chord(&[ALT], LEFT);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1);
}

/// Ctrl+H montre ou cache les entrées dont le nom commence par un point ;
/// cachées, elles ne se choisissent pas.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, ops::tests parcourt les copies, les noms de copie et l'historique"
)]
fn hidden_files_are_shown_on_demand() {
    let fs = memory();
    let (mut session, mut bench) = small(fs.clone());
    // Cachées : la première entrée est « documents ».
    bench.tap(HOME);
    bench.chord(&[CTRL], C);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "documents (copie)").is_ok());
    // Montrées : la première est « .cache ».
    bench.chord(&[CTRL], H);
    bench.tap(HOME);
    bench.chord(&[CTRL], C);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, ".cache (copie)").is_ok());
    // Cachées de nouveau : « .profil » ne se choisit plus ; la dernière
    // entrée est « silex.bin ».
    bench.chord(&[CTRL], H);
    bench.tap(END);
    bench.chord(&[CTRL], C);
    bench.chord(&[CTRL], V);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "silex (copie).bin").is_ok());
    assert!(stat(&fs, ".profil (copie)").is_err());
}

/// Service dont les écritures échouent avec `error` après `left` appels.
struct Refusing {
    inner: MemoryFiles,
    left: usize,
    error: FilesError,
}

impl Refusing {
    fn spend(&mut self) -> Result<(), FilesError> {
        self.left = self.left.checked_sub(1).ok_or(self.error)?;
        Ok(())
    }
}

impl Files for Refusing {
    fn list(
        &mut self,
        dir: &str,
        entry: &mut dyn FnMut(&str, Meta) -> bool,
    ) -> Result<(), FilesError> {
        self.inner.list(dir, entry)
    }
    fn stat(&mut self, path: &str) -> Result<Meta, FilesError> {
        self.inner.stat(path)
    }
    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
        self.inner.read(path, offset, out)
    }
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.spend()?;
        self.inner.write(path, data)
    }
    fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
        self.spend()?;
        self.inner.create_file(path)
    }
    fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.spend()?;
        self.inner.create_with(path, data)
    }
    fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
        self.spend()?;
        self.inner.create_dir(path)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
        self.spend()?;
        self.inner.rename(from, to)
    }
    fn remove(&mut self, path: &str) -> Result<(), FilesError> {
        self.inner.remove(path)
    }
}

/// Quota épuisé ou volume en lecture seule en pleine copie : l'explorateur
/// survit, le nom voulu n'apparaît pas, et ce qui est resté se dit.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, ops::tests parcourt les copies, les noms de copie et l'historique"
)]
fn a_refused_copy_never_shows_half_done_and_the_explorer_lives() {
    for (error, left) in [
        (FilesError::QuotaExceeded, 2),
        (FilesError::ReadOnly, 0),
        (FilesError::Full, 1),
        (FilesError::NoEntropy, 1),
    ] {
        let svc = Rc::new(RefCell::new(Refusing {
            inner: MemoryFiles::sample(),
            left,
            error,
        }));
        let (mut session, mut bench) = small(svc.clone());
        bench.tap(HOME);
        bench.chord(&[CTRL], C);
        bench.tap(DOWN);
        bench.tap(ENTER);
        bench.chord(&[CTRL], V);
        session.run(&mut bench).unwrap();
        assert_eq!(
            svc.borrow_mut().stat("images/documents"),
            Err(FilesError::NotFound),
            "{error:?}"
        );
        let work = svc.borrow_mut().stat("images/copie incomplète 0");
        assert_eq!(work.is_ok(), left > 0, "{error:?}");
        if let Ok(dir) = std::env::var("JASPE_SHOTS") {
            let path = format!("{dir}/copie_{error:?}.ppm");
            std::fs::write(path, pnm(&bench.display).to_binary()).unwrap();
        }
        assert_eq!(session.windows(), 1);
    }
}

/// Chaque refus du service a sa phrase, en français.
#[test]
fn every_refusal_has_its_own_sentence() {
    let all = [
        FilesError::NotFound,
        FilesError::Exists,
        FilesError::NotDir,
        FilesError::IsDir,
        FilesError::NotEmpty,
        FilesError::Denied,
        FilesError::Full,
        FilesError::QuotaExceeded,
        FilesError::ReadOnly,
        FilesError::Locked,
        FilesError::NoEntropy,
        FilesError::BadName,
        FilesError::Unavailable,
        FilesError::Unconfirmed,
    ];
    let mut texts: Vec<&str> = all.iter().map(|e| e.text()).collect();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), all.len());
    assert!(FilesError::QuotaExceeded.text().contains("part de place"));
    assert!(FilesError::ReadOnly.text().contains("lecture seule"));
    assert!(FilesError::Locked.text().contains("verrouillés"));
    // Pas d'aléa n'est ni une lecture seule ni un volume plein : la phrase
    // dit que la machine ne peut pas tirer de hasard, et que rien n'est
    // perdu.
    let no_entropy = FilesError::NoEntropy.text();
    assert!(no_entropy.contains("hasard"), "{no_entropy}");
    assert!(!no_entropy.contains("lecture seule"));
    // Une issue inconnue n'annonce ni réussite ni échec.
    assert!(FilesError::Unconfirmed.text().contains("peut-être"));
}

/// Un volume fermé se dit : ni « vide » ni erreur fatale ; ouvert, Échap
/// relit le dossier et les fichiers reviennent.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, fake::tests::a_locked_volume_refuses_everything_and_resumes_when_opened trace le refus et la reprise"
)]
fn a_locked_volume_is_said_and_reading_resumes_when_it_opens() {
    let fs = memory();
    let (mut session, mut bench) = small(fs.clone());
    session.run(&mut bench).unwrap();
    let open = bench.display.data().to_vec();
    fs.borrow_mut().set_locked(true);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1);
    let locked = bench.display.data().to_vec();
    assert!(locked != open, "le refus se lit à l'écran");
    // Une copie, un renommage, un dossier neuf : refusés, rien ne casse.
    bench.chord(&[CTRL], C);
    bench.chord(&[CTRL], V);
    bench.chord(&[CTRL], N);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1);
    fs.borrow_mut().set_locked(false);
    bench.tap(ESCAPE);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    assert!(bench.display.data() != &locked[..]);
}

/// L'explorateur dessiné, sur l'écran du portable et sur un écran 2560 ×
/// 1600 à l'échelle 2 : le dossier, un élément copié (la ligne d'état le
/// dit), les cachés montrés.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet en 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_explorer_is_drawn_on_both_screens() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2u8, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            let fs = memory();
            let (mut session, mut bench) = desk(fs, screen, scale, theme);
            session.run(&mut bench).unwrap();
            assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
            assert_digest(
                &format!("explorateur_{label}_{suffix}"),
                &pnm(&bench.display),
            );
            bench.tap(DOWN);
            bench.tap(DOWN);
            bench.chord(&[CTRL], C);
            session.run(&mut bench).unwrap();
            assert_digest(
                &format!("explorateur_{label}_copie_{suffix}"),
                &pnm(&bench.display),
            );
            bench.chord(&[CTRL], H);
            session.run(&mut bench).unwrap();
            assert_digest(
                &format!("explorateur_{label}_caches_{suffix}"),
                &pnm(&bench.display),
            );
        }
    }
}

const TAB: u8 = 0x2B;
/// Tab jusqu’au premier bouton de la barre d’outils.
const TOOLBAR_TABS: usize = 1;

/// Au clavier, le focus sur un bouton d'outil montre son nom dans une
/// infobulle opaque sous le bouton ; Échap la retire sans toucher au
/// focus ; passer au bouton voisin montre la sienne. Au pixel près.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet en 1360 × 768 et 2560 × 1600, comparé à des images ; sur l'hôte ; sous Miri, jaspe-ui et jaspe-widgets parcourent l'infobulle"
)]
fn a_focused_tool_shows_its_name_in_a_tip() {
    for (screen, scale, label) in [
        (Size::new(1360, 768), 1u8, "1360x768"),
        (Size::new(2560, 1600), 2u8, "2560x1600"),
    ] {
        for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
            let (mut session, mut bench) = desk(memory(), screen, scale, theme);
            session.run(&mut bench).unwrap();
            let before = pnm(&bench.display);
            for _ in 0..TOOLBAR_TABS {
                bench.tap(TAB);
            }
            session.run(&mut bench).unwrap();
            let with_tip = pnm(&bench.display);
            assert_digest(
                &format!("explorateur_infobulle_{label}_{suffix}"),
                &with_tip,
            );
            bench.tap(ESCAPE);
            session.run(&mut bench).unwrap();
            let without = pnm(&bench.display);
            assert_ne!(with_tip.data, without.data, "Échap retire l'infobulle");
            assert_ne!(before.data, without.data, "le focus reste visible");
            bench.tap(RIGHT);
            session.run(&mut bench).unwrap();
            assert_digest(
                &format!("explorateur_infobulle_suivant_{label}_{suffix}"),
                &pnm(&bench.display),
            );
        }
    }
}

/// Suppr tenue pose la question et n'y répond pas, que la répétition vienne
/// du clavier ou du bureau ; Tab puis Entrée supprime un seul fichier.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet ; sur l'hôte ; sous Miri, a_held_key_never_answers (apps.rs) parcourt la même règle"
)]
fn a_held_delete_removes_nothing() {
    const DELETE: u8 = 0x4C;
    for by_keyboard in [true, false] {
        let fs = memory();
        let screen = Size::new(800, 600);
        let (mut session, mut bench) = desk(fs.clone(), screen, 1, Theme::Dark);
        let count = || {
            let mut n = 0;
            let mut one = |_: &str, _: Meta| {
                n += 1;
                true
            };
            fs.borrow_mut().list("", &mut one).unwrap();
            n
        };
        let before = count();
        bench.tap(END);
        session.run(&mut bench).unwrap();
        let press = |bench: &mut Bench, session: &mut jaspe_bureau::Session<'_, '_>| {
            if by_keyboard {
                bench.hold(DELETE);
            } else {
                bench.events.push_back(jaspe_desktop::DeviceEvent::Key {
                    usage: DELETE,
                    pressed: true,
                });
            }
            for _ in 0..6 {
                session.run(bench).unwrap();
                bench.time.now += 500;
            }
            bench.release(DELETE);
            session.run(bench).unwrap();
        };
        press(&mut bench, &mut session);
        assert_eq!(count(), before, "la question seule");
        press(&mut bench, &mut session);
        assert_eq!(count(), before, "Suppr ne répond pas");
        bench.tap(TAB);
        bench.tap(ENTER);
        session.run(&mut bench).unwrap();
        assert_eq!(count(), before - 1, "un seul");
    }
}
