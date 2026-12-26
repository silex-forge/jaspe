//! L'explorateur de fichiers : les règles du système de fichiers en
//! mémoire qui tient la place d'Ardoise sur l'hôte, puis l'application
//! pilotée au clavier seul, du démarrage à l'écran.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::MemoryFiles;
use jaspe_bureau::{
    FILES, FileKind, Files, FilesError, MAX_PATH, Meta, Services, join, split, valid_name,
    valid_path,
};
use jaspe_geom::Size;
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const DIR: Meta = Meta {
    kind: FileKind::Dir,
    size: 0,
};

const fn file(size: u64) -> Meta {
    Meta {
        kind: FileKind::File,
        size,
    }
}

fn names(fs: &mut dyn Files, dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    fs.list(dir, &mut |name, _| {
        out.push(name.to_owned());
        true
    })
    .unwrap();
    out
}

/// Noms et chemins : ni vide, ni point, ni barre, ni contrôle, 255 octets.
#[test]
fn names_and_paths_are_checked() {
    for good in ["a", "lisez-moi.txt", "été", "a b", "...", ".cache"] {
        assert!(valid_name(good), "{good}");
    }
    for bad in ["", ".", "..", "a/b", "/", "a\nb", "a\0"] {
        assert!(!valid_name(bad), "{bad:?}");
    }
    assert!(valid_name(&"n".repeat(MAX_PATH)));
    assert!(!valid_name(&"n".repeat(MAX_PATH + 1)));
    for good in ["", "a", "a/b", "a/b/c.txt"] {
        assert!(valid_path(good), "{good}");
    }
    for bad in ["/", "/a", "a/", "a//b", "a/../b", "./a"] {
        assert!(!valid_path(bad), "{bad}");
    }
    assert_eq!(join("", "a").as_deref(), Ok("a"));
    assert_eq!(join("a/b", "c").as_deref(), Ok("a/b/c"));
    assert_eq!(join("a", ".."), Err(FilesError::BadName));
    assert_eq!(join("a", "b/c"), Err(FilesError::BadName));
    // Le chemin entier est borné, pas seulement le nom.
    // Un chemin de la longueur limite est admis, un octet de plus non.
    assert!(valid_path(&"n".repeat(MAX_PATH)));
    assert!(!valid_path(&format!("a/{}", "n".repeat(MAX_PATH - 1))));
    let long = "n".repeat(MAX_PATH - 2);
    assert_eq!(join("a", &long).map(|p| p.len()), Ok(MAX_PATH));
    assert_eq!(join("ab", &long), Err(FilesError::BadName));
    assert_eq!(split("a/b/c"), ("a/b", "c"));
    assert_eq!(split("a"), ("", "a"));
    assert_eq!(split(""), ("", ""));
}

/// Le système de fichiers en mémoire tient les règles qu'un vrai tiendra.
#[test]
fn the_memory_files_keep_the_rules_of_a_file_system() {
    let mut fs = MemoryFiles::new();
    assert_eq!(names(&mut fs, ""), Vec::<String>::new());
    assert_eq!(fs.stat(""), Ok(DIR));
    fs.create_dir("docs").unwrap();
    fs.create_file("docs/b.txt").unwrap();
    fs.create_file("docs/a.txt").unwrap();
    fs.create_dir("docs/sous").unwrap();
    fs.write("docs/a.txt", b"bonjour").unwrap();
    fs.write("zeta", b"z").unwrap();
    // Liste : le dossier seul, pas ses petits-enfants, dans l'ordre des noms.
    assert_eq!(names(&mut fs, ""), ["docs", "zeta"]);
    assert_eq!(names(&mut fs, "docs"), ["a.txt", "b.txt", "sous"]);
    let mut seen = Vec::new();
    fs.list("docs", &mut |name, meta| {
        seen.push((name.to_owned(), meta));
        seen.len() < 2
    })
    .unwrap();
    assert_eq!(
        seen,
        [("a.txt".to_owned(), file(7)), ("b.txt".to_owned(), file(0))],
        "la liste s'arrête quand on le lui dit"
    );
    assert_eq!(fs.stat("docs"), Ok(DIR));
    assert_eq!(fs.stat("docs/a.txt"), Ok(file(7)));
    assert_eq!(fs.stat("docs/rien"), Err(FilesError::NotFound));
    // Lecture par morceaux.
    let mut buf = [0u8; 4];
    assert_eq!(fs.read("docs/a.txt", 0, &mut buf), Ok(4));
    assert_eq!(&buf, b"bonj");
    assert_eq!(fs.read("docs/a.txt", 4, &mut buf), Ok(3));
    assert_eq!(&buf[..3], b"our");
    assert_eq!(fs.read("docs/a.txt", 7, &mut buf), Ok(0));
    assert_eq!(fs.read("docs/a.txt", u64::MAX, &mut buf), Ok(0));
    assert_eq!(fs.read("docs", 0, &mut buf), Err(FilesError::IsDir));
    assert_eq!(fs.read("rien", 0, &mut buf), Err(FilesError::NotFound));
    // Refus.
    assert_eq!(fs.create_dir("docs"), Err(FilesError::Exists));
    for taken in ["docs/a.txt", "docs"] {
        let before = fs.used();
        assert_eq!(fs.create_with(taken, b"neuf"), Err(FilesError::Exists));
        assert_eq!(fs.used(), before, "rien n'a changé");
    }
    assert_eq!(fs.create_file("docs/a.txt"), Err(FilesError::Exists));
    assert_eq!(fs.create_file("rien/a"), Err(FilesError::NotFound));
    assert_eq!(fs.create_file("zeta/a"), Err(FilesError::NotDir));
    assert_eq!(fs.list("zeta", &mut |_, _| true), Err(FilesError::NotDir));
    assert_eq!(fs.list("rien", &mut |_, _| true), Err(FilesError::NotFound));
    for bad in ["/docs", "docs/", "docs//x", "docs/../x", "."] {
        assert_eq!(fs.create_file(bad), Err(FilesError::BadName), "{bad}");
        assert_eq!(fs.stat(bad), Err(FilesError::BadName), "{bad}");
    }
    assert_eq!(fs.create_dir(""), Err(FilesError::Exists));
    assert_eq!(fs.remove(""), Err(FilesError::Denied));
    assert_eq!(fs.remove("docs"), Err(FilesError::NotEmpty));
    assert_eq!(fs.remove("rien"), Err(FilesError::NotFound));
    // Renommer : sans écraser, et un dossier emmène ce qu'il contient.
    assert_eq!(
        fs.rename("docs/a.txt", "docs/b.txt"),
        Err(FilesError::Exists)
    );
    assert_eq!(fs.rename("rien", "x"), Err(FilesError::NotFound));
    assert_eq!(fs.rename("zeta", "rien/x"), Err(FilesError::NotFound));
    assert_eq!(fs.rename("docs", "docs/sous/x"), Err(FilesError::BadName));
    // Un descendant n'aurait plus de chemin valide : rien ne bouge.
    let long = "l".repeat(250);
    assert_eq!(fs.rename("docs", &long), Err(FilesError::BadName));
    assert!(fs.stat("docs/a.txt").is_ok() && fs.stat(&long).is_err());
    fs.rename("docs/a.txt", "alpha").unwrap();
    assert_eq!(fs.stat("alpha"), Ok(file(7)));
    assert_eq!(fs.stat("docs/a.txt"), Err(FilesError::NotFound));
    fs.create_file("docs/sous/f").unwrap();
    fs.rename("docs", "papiers").unwrap();
    assert_eq!(names(&mut fs, ""), ["alpha", "papiers", "zeta"]);
    assert_eq!(names(&mut fs, "papiers"), ["b.txt", "sous"]);
    assert_eq!(fs.stat("papiers/sous/f"), Ok(file(0)));
    assert_eq!(fs.stat("docs"), Err(FilesError::NotFound));
    // Un nom qui commence comme un autre n'est pas son enfant.
    fs.create_dir("papiers-2").unwrap();
    assert_eq!(names(&mut fs, "papiers"), ["b.txt", "sous"]);
    fs.rename("papiers", "p").unwrap();
    assert_eq!(fs.stat("papiers-2"), Ok(DIR));
    // Supprimer.
    fs.remove("p/sous/f").unwrap();
    fs.remove("p/sous").unwrap();
    fs.remove("p/b.txt").unwrap();
    fs.remove("p").unwrap();
    assert_eq!(names(&mut fs, ""), ["alpha", "papiers-2", "zeta"]);
}

/// La place est comptée : octets des contenus et des noms.
#[test]
fn the_memory_files_run_out_of_room() {
    let mut fs = MemoryFiles::with_capacity(16);
    fs.write("abcd", b"12345678").unwrap();
    assert_eq!(fs.write("e", b"1234"), Err(FilesError::Full));
    assert_eq!(fs.stat("e"), Err(FilesError::NotFound), "rien à moitié");
    assert_eq!(fs.create_dir("12345"), Err(FilesError::Full));
    fs.create_dir("1234").unwrap();
    assert_eq!(fs.create_file("x"), Err(FilesError::Full));
    // Remplacer un contenu rend sa place ; supprimer aussi.
    fs.write("abcd", b"1").unwrap();
    fs.create_file("x").unwrap();
    fs.remove("1234").unwrap();
    fs.write("x", b"1234567890").unwrap();
    assert_eq!(fs.write("abcd", b"12"), Err(FilesError::Full));
    assert_eq!(fs.stat("abcd"), Ok(file(1)), "l'ancien contenu reste");
    // Renommer vers un nom plus long compte aussi.
    assert_eq!(fs.rename("x", "xy"), Err(FilesError::Full));
    fs.rename("abcd", "a").unwrap();
    fs.rename("x", "xyzt").unwrap();
}

/// Le jeu d'essai de l'hôte : de quoi parcourir, lire et refuser.
#[test]
fn the_sample_has_folders_a_text_and_a_binary() {
    let mut fs = MemoryFiles::sample();
    assert_eq!(
        names(&mut fs, ""),
        [
            "documents",
            "images",
            "journal.log",
            "lisez-moi.txt",
            "silex.bin"
        ]
    );
    assert_eq!(names(&mut fs, "images"), Vec::<String>::new());
    assert!(names(&mut fs, "documents").len() >= 2);
    let mut buf = [0u8; 4096];
    let n = fs.read("lisez-moi.txt", 0, &mut buf).unwrap();
    assert!(core::str::from_utf8(&buf[..n]).unwrap().lines().count() >= 3);
    let n = fs.read("silex.bin", 0, &mut buf).unwrap();
    assert!(core::str::from_utf8(&buf[..n]).is_err());
}

const SMALL: Size = Size::new(800, 600);
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const TAB: u8 = 0x2B;
const BACKSPACE: u8 = 0x2A;
const DELETE: u8 = 0x4C;
const END: u8 = 0x4D;
const UP: u8 = 0x52;
const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;
const N: u8 = 0x11;
const R: u8 = 0x15;
const F2: u8 = 0x3B;

type Shared = Rc<RefCell<MemoryFiles>>;

fn explorer(fs: &Shared, theme: Theme) -> jaspe_bureau::Session<'static, 'static> {
    let mut setup = setup_for(SMALL, theme);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            ..Services::default()
        },
    )
    .unwrap();
    assert_eq!(session.windows(), 1);
    session
}

fn stat(fs: &Shared, path: &str) -> Result<Meta, FilesError> {
    fs.borrow_mut().stat(path)
}

/// Tout l'explorateur au clavier, sans souris : ouvrir un dossier, créer,
/// renommer, supprimer (en deux temps), annuler, lire un texte, revenir ;
/// chaque refus du système de fichiers laisse tout en place.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, the_memory_files_keep_the_rules_of_a_file_system parcourt le système de fichiers et les tests de jaspe-widgets la liste et le champ"
)]
fn the_explorer_is_driven_from_the_keyboard_alone() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = explorer(&fs, Theme::Dark);
    let mut bench = Bench::sized(SMALL);
    let mut play = |bench: &mut Bench| session.run(bench).unwrap();

    // Entrée ouvre le dossier choisi (le premier : « documents ») ;
    // Ctrl+Maj+N y crée un dossier.
    bench.tap(ENTER);
    bench.chord(&[CTRL, SHIFT], N);
    bench.type_text("projets");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets"), Ok(DIR));
    assert_eq!(stat(&fs, "projets"), Err(FilesError::NotFound));

    // Le dossier créé est choisi : Ctrl+R le renomme, son nom déjà dans
    // le champ.
    bench.chord(&[CTRL], R);
    bench.tap(END);
    bench.type_text("-2");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2"), Ok(DIR));
    assert_eq!(stat(&fs, "documents/projets"), Err(FilesError::NotFound));

    // F2 renomme aussi ; Ctrl+R et Retour arrière rendent l'ancien nom.
    bench.tap(F2);
    bench.tap(END);
    bench.type_text("x");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2x"), Ok(DIR));
    bench.chord(&[CTRL], R);
    bench.tap(END);
    bench.tap(BACKSPACE);
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2"), Ok(DIR));

    // Suppr demande ; Suppr encore ne répond pas, Tab puis Entrée supprime.
    bench.tap(DELETE);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2"), Ok(DIR), "une seule fois");
    bench.tap(DELETE);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2"), Ok(DIR), "Suppr encore");
    bench.tap(TAB);
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/projets-2"), Err(FilesError::NotFound));

    // Ctrl+N crée un fichier vide.
    bench.chord(&[CTRL], N);
    bench.type_text("notes.txt");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents/notes.txt"), Ok(file(0)));

    // Un nom pris est refusé, un nom à barre aussi ; Échap annule.
    let before = names(&mut *fs.borrow_mut(), "documents");
    bench.chord(&[CTRL, SHIFT], N);
    bench.type_text("notes.txt");
    bench.tap(ENTER);
    bench.tap(ESCAPE);
    bench.chord(&[CTRL], N);
    bench.type_text("a/b");
    bench.tap(ENTER);
    bench.tap(ESCAPE);
    bench.chord(&[CTRL, SHIFT], N);
    bench.type_text("brouillon");
    bench.tap(ESCAPE);
    play(&mut bench);
    assert_eq!(names(&mut *fs.borrow_mut(), "documents"), before);
    assert_eq!(stat(&fs, "documents/notes.txt"), Ok(file(0)));
    assert_eq!(stat(&fs, "a"), Err(FilesError::NotFound));

    // « Annuler » répond à Entrée ; la demande suivante est neuve.
    bench.tap(DELETE);
    bench.tap(ENTER);
    bench.tap(UP);
    bench.tap(DELETE);
    play(&mut bench);
    assert_eq!(names(&mut *fs.borrow_mut(), "documents"), before);
    bench.tap(ESCAPE);

    // Retour arrière remonte ; le dossier quitté est choisi, et un dossier
    // plein ne se supprime pas.
    bench.tap(BACKSPACE);
    bench.tap(DELETE);
    bench.tap(TAB);
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "documents"), Ok(DIR));
    assert_eq!(names(&mut *fs.borrow_mut(), "documents"), before);

    // Un binaire ne s'ouvre pas ; un texte se lit, et rien ne se crée tant
    // qu'on le lit ; Retour arrière revient au dossier.
    bench.tap(END);
    bench.tap(ENTER);
    bench.chord(&[CTRL], N);
    bench.type_text("pendant");
    bench.tap(ESCAPE);
    bench.tap(UP);
    bench.tap(UP);
    bench.tap(ENTER);
    bench.chord(&[CTRL], N);
    bench.type_text("x");
    bench.tap(ENTER);
    bench.tap(DELETE);
    bench.tap(DELETE);
    play(&mut bench);
    assert_eq!(stat(&fs, "x"), Err(FilesError::NotFound));
    assert_eq!(stat(&fs, "pendant"), Err(FilesError::NotFound));
    assert!(
        stat(&fs, "lisez-moi.txt").is_ok(),
        "rien supprimé en lisant"
    );
    bench.tap(BACKSPACE);
    bench.chord(&[CTRL, SHIFT], N);
    bench.type_text("fin");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "fin"), Ok(DIR), "revenu à la racine");

    // À la racine, Retour arrière ne fait rien.
    bench.tap(BACKSPACE);
    bench.chord(&[CTRL], N);
    bench.type_text("racine");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(stat(&fs, "racine"), Ok(file(0)));
    assert_eq!(session.windows(), 1);
}

/// Sans service de fichiers, l'application le dit et ne fait rien.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn without_a_file_service_the_explorer_says_so() {
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let mut session = jaspe_bureau::session(setup).unwrap();
    assert_eq!(session.windows(), 1);
    let mut bench = Bench::sized(SMALL);
    bench.tap(ENTER);
    bench.chord(&[CTRL], N);
    bench.tap(DELETE);
    session.run(&mut bench).unwrap();
    assert_digest("fichiers_800x600_sans_service_sombre", &pnm(&bench.display));
}

/// L'explorateur à l'écran, sur l'écran du portable : le dossier, la
/// saisie d'un nom, un texte lu.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_explorer_is_drawn() {
    for (theme, suffix) in [(Theme::Dark, "sombre"), (Theme::Light, "clair")] {
        let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
        let mut session = explorer(&fs, theme);
        let mut bench = Bench::sized(SMALL);
        session.run(&mut bench).unwrap();
        assert!(bench.display.data().iter().all(|p| *p != 0xFF00_FF00));
        assert_digest(&format!("fichiers_800x600_{suffix}"), &pnm(&bench.display));
        if theme == Theme::Light {
            continue;
        }
        bench.chord(&[CTRL, SHIFT], N);
        bench.type_text("projets");
        session.run(&mut bench).unwrap();
        assert_digest("fichiers_800x600_nouveau_sombre", &pnm(&bench.display));
        bench.tap(ESCAPE);
        bench.tap(DELETE);
        session.run(&mut bench).unwrap();
        assert_digest("fichiers_800x600_supprimer_sombre", &pnm(&bench.display));
        bench.tap(ESCAPE);
        bench.tap(END);
        bench.tap(UP);
        bench.tap(UP);
        bench.tap(ENTER);
        session.run(&mut bench).unwrap();
        assert_digest("fichiers_800x600_texte_sombre", &pnm(&bench.display));
    }
}

/// Service qui meurt puis revient avec un volume neuf, comme `ardoised`
/// relancé sur son volume en mémoire.
struct Mortal {
    inner: MemoryFiles,
    dead: bool,
}

impl Mortal {
    fn alive(&mut self) -> Result<&mut MemoryFiles, FilesError> {
        if self.dead {
            Err(FilesError::Unavailable)
        } else {
            Ok(&mut self.inner)
        }
    }
}

impl Files for Mortal {
    fn list(
        &mut self,
        dir: &str,
        entry: &mut dyn FnMut(&str, Meta) -> bool,
    ) -> Result<(), FilesError> {
        self.alive()?.list(dir, entry)
    }
    fn stat(&mut self, path: &str) -> Result<Meta, FilesError> {
        self.alive()?.stat(path)
    }
    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, FilesError> {
        self.alive()?.read(path, offset, out)
    }
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.alive()?.write(path, data)
    }
    fn create_file(&mut self, path: &str) -> Result<(), FilesError> {
        self.alive()?.create_file(path)
    }
    fn create_with(&mut self, path: &str, data: &[u8]) -> Result<(), FilesError> {
        self.alive()?.create_with(path, data)
    }
    fn create_dir(&mut self, path: &str) -> Result<(), FilesError> {
        self.alive()?.create_dir(path)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FilesError> {
        self.alive()?.rename(from, to)
    }
    fn remove(&mut self, path: &str) -> Result<(), FilesError> {
        self.alive()?.remove(path)
    }
}

/// Le service meurt sous l'explorateur : au premier refus, la liste
/// d'avant ne reste pas à l'écran — le dossier est relu, et ce qui ne se
/// lit plus n'est plus montré. Le service revenu (volume neuf), Échap
/// relit le dossier : on agit sur ce qui existe, pas sur un souvenir.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à une image ; sur l'hôte ; sous Miri, the_memory_files_keep_the_rules_of_a_file_system parcourt le système de fichiers"
)]
fn after_the_service_died_the_list_is_read_again() {
    let fs = Rc::new(RefCell::new(Mortal {
        inner: MemoryFiles::sample(),
        dead: false,
    }));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    let before = pnm(&bench.display);

    // Mort : la suppression demandée est refusée, la liste se vide.
    fs.borrow_mut().dead = true;
    bench.tap(DELETE);
    bench.tap(TAB);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_digest("fichiers_800x600_mort_sombre", &pnm(&bench.display));

    // Revenu avec un volume neuf, qui n'a qu'un dossier : Échap relit.
    {
        let mut fs = fs.borrow_mut();
        fs.inner = MemoryFiles::new();
        fs.inner.create_dir("zeta").unwrap();
        fs.dead = false;
    }
    bench.tap(ESCAPE);
    // Entrée ouvre ce qui est montré — « zeta », pas « documents » — et le
    // dossier créé ensuite y tombe.
    bench.tap(ENTER);
    bench.chord(&[CTRL, SHIFT], N);
    bench.type_text("neuf");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    let mut fs = fs.borrow_mut();
    assert_eq!(fs.inner.stat("zeta/neuf"), Ok(DIR));
    assert_eq!(fs.inner.stat("neuf"), Err(FilesError::NotFound));
    assert!(before.data != pnm(&bench.display).data);
}

/// La plateforme dit ce qu'il faut savoir du volume (« en mémoire, rien ne
/// survit à l'arrêt ») : l'explorateur le montre dans la ligne d'état du
/// dossier personnel, et seulement là.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn the_explorer_says_what_the_platform_says_of_the_volume() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = &[FILES];
    let files: Rc<RefCell<dyn Files>> = fs.clone();
    let mut session = jaspe_bureau::session_with(
        setup,
        Services {
            files: Some(files),
            files_note: Some(String::from(
                "Volume en mémoire : rien ne survit à l'arrêt.",
            )),
            ..Services::default()
        },
    )
    .unwrap();
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    assert_digest("fichiers_800x600_note_sombre", &pnm(&bench.display));
    // Dans un sous-dossier la ligne d'état redevient celle de toujours :
    // la même image qu'un explorateur sans note au même endroit.
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    let with_note = pnm(&bench.display);
    let mut plain = explorer(&fs, Theme::Dark);
    let mut other = Bench::sized(SMALL);
    other.tap(ENTER);
    plain.run(&mut other).unwrap();
    assert!(with_note.data == pnm(&other.display).data);
}

/// La confirmation vaut pour l'entrée que la question nomme.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, the_memory_files_keep_the_rules_of_a_file_system parcourt la suppression"
)]
fn a_delete_asked_for_one_entry_does_not_remove_another() {
    const DOWN: u8 = 0x51;
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = explorer(&fs, Theme::Dark);
    let mut bench = Bench::sized(SMALL);
    // « documents » est choisi : Suppr demande, Entrée garde ; Bas, Suppr :
    // demande pour « images », ne supprime rien.
    bench.tap(DELETE);
    bench.tap(ENTER);
    bench.tap(DOWN);
    bench.tap(DELETE);
    session.run(&mut bench).unwrap();
    assert!(stat(&fs, "documents").is_ok() && stat(&fs, "images").is_ok());
    // Tab, Entrée : « images », nommé, part ; « documents » reste.
    bench.tap(TAB);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(stat(&fs, "images"), Err(FilesError::NotFound));
    assert!(stat(&fs, "documents").is_ok());
}
