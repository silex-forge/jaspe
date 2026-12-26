//! « Notes » écrit dans un fichier : ouvrir, enregistrer, enregistrer sous,
//! au clavier et à la souris, par le trait `Files` ; et l'explorateur qui
//! ouvre un texte dans « Notes ».

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Bench, pnm, setup_for};
use jaspe_bureau::fake::MemoryFiles;
use jaspe_bureau::{FILES, Files, FilesError, NOTES, Services};
use jaspe_geom::{Point, Size};
use jaspe_testkit::assert_digest;
use jaspe_theme::Theme;

const SMALL: Size = Size::new(800, 600);
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const DELETE: u8 = 0x4C;
const DOWN: u8 = 0x51;
/// Deuxième ligne du document dans la fenêtre de « Notes ».
const LINE_2: Point = Point::new(200, 170);
const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;
const O: u8 = 0x12;
const S: u8 = 0x16;

type Shared = Rc<RefCell<MemoryFiles>>;

fn session(
    fs: Option<&Shared>,
    start: &'static [usize],
) -> jaspe_bureau::Session<'static, 'static> {
    let mut setup = setup_for(SMALL, Theme::Dark);
    setup.autostart = start;
    let files = fs.map(|fs| {
        let files: Rc<RefCell<dyn Files>> = fs.clone();
        files
    });
    jaspe_bureau::session_with(
        setup,
        Services {
            files,
            ..Services::default()
        },
    )
    .unwrap()
}

/// Contenu entier d'un fichier du faux.
fn content(fs: &Shared, path: &str) -> Result<String, FilesError> {
    let mut buf = vec![0u8; 4096];
    let n = fs.borrow_mut().read(path, 0, &mut buf)?;
    Ok(String::from_utf8(buf[..n].to_vec()).unwrap())
}

/// Tout au clavier : écrire des lignes, enregistrer (le nom est demandé la
/// première fois), enregistrer encore (plus de question), enregistrer
/// sous, ouvrir un autre fichier, abandonner une question ; chaque refus
/// laisse le document et son fichier en place.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, the_memory_files_keep_the_rules_of_a_file_system (tests/fichiers.rs) parcourt l'écriture et les tests de jaspe-widgets la liste et le champ"
)]
fn notes_write_and_read_files_from_the_keyboard() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    let mut play = |bench: &mut Bench| session.run(bench).unwrap();

    // Deux lignes, puis Ctrl+S : sans fichier, le nom est demandé.
    for line in ["pain", "lait"] {
        bench.type_text(line);
        bench.tap(ENTER);
    }
    bench.chord(&[CTRL], S);
    play(&mut bench);
    assert_eq!(content(&fs, "liste.txt"), Err(FilesError::NotFound));
    bench.type_text("documents/liste.txt");
    bench.tap(ENTER);
    play(&mut bench);
    assert_eq!(content(&fs, "documents/liste.txt").unwrap(), "pain\nlait\n");

    // Une ligne de plus, Ctrl+S : le même fichier, sans question.
    bench.type_text("oeufs");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    play(&mut bench);
    assert_eq!(
        content(&fs, "documents/liste.txt").unwrap(),
        "pain\nlait\noeufs\n"
    );

    // Ctrl+Maj+S : un autre nom ; le document le suit.
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("copie.txt");
    bench.tap(ENTER);
    bench.type_text("sel");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    play(&mut bench);
    assert_eq!(
        content(&fs, "copie.txt").unwrap(),
        "pain\nlait\noeufs\nsel\n"
    );
    assert_eq!(
        content(&fs, "documents/liste.txt").unwrap(),
        "pain\nlait\noeufs\n"
    );

    // Une question abandonnée n'écrit rien.
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("jamais.txt");
    bench.tap(ESCAPE);
    play(&mut bench);
    assert_eq!(content(&fs, "jamais.txt"), Err(FilesError::NotFound));

    // Ctrl+O ouvre un autre texte : ses lignes remplacent le document, et
    // l'enregistrement suivant va dans ce fichier-là.
    bench.chord(&[CTRL], O);
    bench.type_text("documents/courses.txt");
    bench.tap(ENTER);
    bench.type_text("riz");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    play(&mut bench);
    assert_eq!(
        content(&fs, "documents/courses.txt").unwrap(),
        "pain\nsel\ncafé\nriz\n"
    );
    assert_eq!(
        content(&fs, "copie.txt").unwrap(),
        "pain\nlait\noeufs\nsel\n"
    );

    // Refus : un fichier absent, un binaire, un dossier. Le document reste
    // celui de « courses.txt ».
    for path in ["absent.txt", "silex.bin", "documents"] {
        bench.chord(&[CTRL], O);
        bench.type_text(path);
        bench.tap(ENTER);
        bench.tap(ESCAPE);
    }
    bench.chord(&[CTRL], S);
    play(&mut bench);
    assert_eq!(
        content(&fs, "documents/courses.txt").unwrap(),
        "pain\nsel\ncafé\nriz\n",
        "aucun refus n'a touché au document"
    );
    assert_eq!(
        fs.borrow_mut().stat("absent.txt"),
        Err(FilesError::NotFound)
    );
}

/// Enregistrer dans un volume plein, ou sous un nom refusé : le refus se
/// lit, la question reste ouverte, rien n'est perdu.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, the_memory_files_run_out_of_room (tests/fichiers.rs) parcourt le volume plein"
)]
fn a_refused_save_keeps_the_document_and_asks_again() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::with_capacity(24)));
    let mut session = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("une ligne bien trop longue pour ce volume");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    bench.type_text("a.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "a.txt"), Err(FilesError::NotFound));
    assert_digest("notes_800x600_plein_sombre", &pnm(&bench.display));
    // La question est restée ouverte : un nom refusé, puis Échap.
    bench.type_text("/..");
    bench.tap(ENTER);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    assert_eq!(fs.borrow_mut().stat("a.txt/.."), Err(FilesError::BadName));
}

/// Sans service de fichiers, « Notes » garde ses lignes en mémoire et le
/// dit quand on veut enregistrer.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à une image ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn without_a_file_service_notes_say_so() {
    let mut session = session(None, &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("pain");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();
    assert_digest("notes_800x600_sans_service_sombre", &pnm(&bench.display));
    // « Enregistrer sous » ne demande pas de chemin non plus : ce qu'on
    // tape ensuite reste une ligne du texte.
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("lait");
    bench.tap(ENTER);
    bench.chord(&[CTRL, SHIFT], S);
    session.run(&mut bench).unwrap();
    assert_digest(
        "notes_800x600_sans_service_sous_sombre",
        &pnm(&bench.display),
    );
}

/// À la souris : le bouton « Ajouter », puis les outils Enregistrer et
/// Ouvrir de la barre ; le nom se tape, Entrée le valide.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn notes_are_saved_and_opened_with_the_mouse() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    assert_digest("notes_800x600_vide_sombre", &pnm(&bench.display));
    // La fenêtre s'ouvre en (89, 33), zone cliente en (90, 68) ; les
    // outils font 36 px : Ouvrir, Enregistrer, Enregistrer sous.
    let tool = |n: i32| Point::new(90 + 8 + 12 + 18 + 36 * n, 68 + 8 + 4 + 18);
    let click = |bench: &mut Bench, at: Point| {
        bench.point_at(at);
        bench.button(true);
        bench.button(false);
    };
    bench.type_text("pain");
    bench.tap(ENTER);
    click(&mut bench, tool(1));
    bench.type_text("souris.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "souris.txt").unwrap(), "pain\n");
    assert_digest("notes_800x600_enregistre_sombre", &pnm(&bench.display));
    click(&mut bench, tool(0));
    session.run(&mut bench).unwrap();
    assert_digest("notes_800x600_ouvrir_sombre", &pnm(&bench.display));
    bench.type_text("documents/courses.txt");
    bench.tap(ENTER);
    click(&mut bench, tool(2));
    bench.type_text("double.txt");
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "double.txt").unwrap(), "pain\nsel\ncafé\n");
    assert_digest("notes_800x600_ouvert_sombre", &pnm(&bench.display));
    // Un clic choisit la deuxième ligne, Suppr la retire.
    click(&mut bench, LINE_2);
    bench.tap(DELETE);
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "double.txt").unwrap(), "pain\ncafé\n");
}

/// Dans l'explorateur, Entrée sur un `.txt` l'ouvre dans « Notes » : une
/// fenêtre de plus, devant, avec ses lignes ; ce qu'on y ajoute et
/// enregistre va dans ce fichier. Un second clic sur la rangée fait de
/// même. Un fichier qui n'est pas un `.txt` reste lu dans l'explorateur.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à une image ; sur l'hôte ; le lancement demandé par une application n'est pas parcouru sous Miri"
)]
fn the_explorer_opens_a_text_in_notes() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(Some(&fs), &[FILES]);
    let mut bench = Bench::sized(SMALL);
    // « documents », puis « courses.txt » (premier fichier du dossier).
    bench.tap(ENTER);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2);
    assert_digest("notes_800x600_depuis_fichiers_sombre", &pnm(&bench.display));
    bench.type_text("riz");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "documents/courses.txt").unwrap(),
        "pain\nsel\ncafé\nriz\n"
    );
    drop(session);

    // À la souris : un clic choisit « lisez-moi.txt » (quatrième rangée
    // du dossier personnel), un second l'ouvre.
    let mut session = self::session(Some(&fs), &[FILES]);
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    let row = Point::new(90 + 8 + 60, 68 + 8 + 44 + 8 + 20 + 8 + 28 * 3 + 14);
    for _ in 0..2 {
        bench.point_at(row);
        bench.button(true);
        bench.button(false);
    }
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 2);

    // Un binaire : pas de « Notes », l'explorateur dit qu'il ne se lit pas.
    let mut session = self::session(Some(&fs), &[FILES]);
    let mut bench = Bench::sized(SMALL);
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.tap(DOWN);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(session.windows(), 1);
}

const TAB: u8 = 0x2B;
const UP: u8 = 0x52;
const HOME: u8 = 0x4A;
const LOGO: u8 = 0xE3;
/// « Q » sur un clavier français.
const Q: u8 = 0x04;
/// Le bouton d'arrêt, en bas du rail d'un écran de 800 × 600.
const POWER: Point = Point::new(28, 600 - 8 - 20);

/// « Notes » ne perd pas un texte sans le demander : fermer la fenêtre
/// d'un document modifié pose la question — Enregistrer, Ne pas
/// enregistrer, Annuler —, au clavier ; un document intact se ferme sans
/// rien demander.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à des images ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn notes_ask_before_closing_a_modified_text() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let close = |bench: &mut Bench| bench.chord(&[LOGO], Q);

    // Intact : la fenêtre se ferme.
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    close(&mut bench);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 0, "rien à perdre, rien à demander");

    // Modifié : la question ; Échap l'annule, la fenêtre et le texte
    // restent.
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("pain");
    bench.tap(ENTER);
    close(&mut bench);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1, "retenue");
    assert_digest("notes_800x600_fermer_sombre", &pnm(&bench.display));
    bench.tap(ESCAPE);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1, "annulé");
    assert_digest("notes_800x600_fermer_annule_sombre", &pnm(&bench.display));
    // Le premier bouton, « Annuler », a le clavier et fait de même.
    close(&mut bench);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1, "annulé par son bouton");
    // « Enregistrer », le dernier : sans fichier, le chemin est demandé ;
    // une fois écrit, la fenêtre se ferme.
    close(&mut bench);
    bench.tap(TAB);
    bench.tap(TAB);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1, "le chemin d'abord");
    bench.type_text("garde.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "garde.txt").unwrap(), "pain\n");
    assert_eq!(s.windows(), 0, "enregistré, puis fermé");

    // « Ne pas enregistrer » : fermé, rien d'écrit.
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("perdu");
    bench.tap(ENTER);
    close(&mut bench);
    bench.tap(TAB);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 0);
    assert_eq!(content(&fs, "garde.txt").unwrap(), "pain\n");

    // Un enregistrement refusé ne ferme rien : le texte reste, « modifié ».
    let full: Shared = Rc::new(RefCell::new(MemoryFiles::with_capacity(8)));
    let mut s = session(Some(&full), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("bien trop long pour ce volume");
    bench.tap(ENTER);
    close(&mut bench);
    bench.tap(TAB);
    bench.tap(TAB);
    bench.tap(ENTER);
    bench.type_text("a.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 1, "pas enregistré, pas fermé");
    assert_digest("notes_800x600_fermer_refus_sombre", &pnm(&bench.display));
}

/// Le bouton d'arrêt du bureau pose la même question : l'arrêt attend
/// que le texte soit enregistré ou abandonné. Et ouvrir un fichier
/// par-dessus un texte modifié la pose aussi.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, a_small_desktop_composes_every_layer (jaspe-desktop) parcourt la même composition"
)]
fn notes_hold_the_shutdown_and_the_opening_of_another_file() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let click = |bench: &mut Bench, at: Point| {
        bench.point_at(at);
        bench.button(true);
        bench.button(false);
    };
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("à garder");
    bench.tap(ENTER);
    // Le bouton demande d'abord confirmation ; « Éteindre » (Tab, Entrée)
    // consulte les fenêtres, et « Notes » retient l'arrêt.
    click(&mut bench, POWER);
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 2, "la confirmation s'ouvre");
    bench.tap(0x2B);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    s.run(&mut bench).unwrap();
    assert!(bench.requests.is_empty(), "arrêt retenu");
    assert_eq!(s.windows(), 1, "la confirmation est partie, Notes reste");
    assert_digest("notes_800x600_arret_sombre", &pnm(&bench.display));
    // « Ne pas enregistrer », à la souris : le deuxième bouton.
    click(&mut bench, Point::new(264, 376));
    s.run(&mut bench).unwrap();
    assert_eq!(s.windows(), 0, "abandonné : la fenêtre part");
    click(&mut bench, POWER);
    s.run(&mut bench).unwrap();
    bench.tap(0x2B);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    s.run(&mut bench).unwrap();
    assert_eq!(bench.requests, [jaspe_bureau::Request::PowerOff]);

    // Ctrl+O sur un texte modifié : la question ; « Annuler » garde tout.
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("brouillon");
    bench.tap(ENTER);
    bench.chord(&[CTRL], O);
    bench.tap(ESCAPE);
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("brouillon.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "brouillon.txt").unwrap(), "brouillon\n");
    // « Ne pas enregistrer » : le chemin est demandé, l'autre fichier
    // remplace le texte.
    bench.type_text("jeté");
    bench.tap(ENTER);
    bench.chord(&[CTRL], O);
    bench.tap(TAB);
    bench.tap(ENTER);
    bench.type_text("documents/courses.txt");
    bench.tap(ENTER);
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("relu.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "relu.txt").unwrap(), "pain\nsel\ncafé\n");
    assert_eq!(content(&fs, "brouillon.txt").unwrap(), "brouillon\n");
    // « Enregistrer » : le texte part dans son fichier, puis la question
    // du chemin à ouvrir.
    bench.type_text("thé");
    bench.tap(ENTER);
    bench.chord(&[CTRL], O);
    bench.tap(TAB);
    bench.tap(TAB);
    bench.tap(ENTER);
    bench.type_text("brouillon.txt");
    bench.tap(ENTER);
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("fin.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "relu.txt").unwrap(), "pain\nsel\ncafé\nthé\n");
    assert_eq!(content(&fs, "fin.txt").unwrap(), "brouillon\n");
}

/// Une ligne existante se corrige : Entrée sur la ligne choisie (ou un
/// second clic) la met dans le champ, où le curseur se déplace, où l'on
/// insère, supprime et sélectionne ; Entrée la remplace, Échap abandonne.
/// Une ligne neuve s'insère après la ligne choisie.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, comparé à une image ; sur l'hôte ; sous Miri, les tests de jaspe-widgets parcourent le champ (curseur, sélection) et la liste"
)]
fn an_existing_line_is_edited_in_place() {
    const LEFT: u8 = 0x50;
    const BACKSPACE: u8 = 0x2A;
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    for line in ["pain", "laid", "oeufs"] {
        bench.type_text(line);
        bench.tap(ENTER);
    }
    // Maj+Tab : du champ à la liste, la dernière ligne choisie ; Haut :
    // « laid » ; Entrée : dans le champ, curseur à la fin.
    bench.chord(&[SHIFT], TAB);
    bench.tap(UP);
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_digest("notes_800x600_corriger_sombre", &pnm(&bench.display));
    // Retour arrière ôte le « d », « t » le remplace ; Début, puis
    // « du » et une espace insérés en tête.
    bench.tap(BACKSPACE);
    bench.type_text("t");
    bench.tap(HOME);
    bench.type_text("du ");
    bench.tap(ENTER);
    // Le champ est rendu à l'écriture : la ligne neuve suit la ligne
    // corrigée.
    bench.type_text("beurre");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    bench.type_text("corrige.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "corrige.txt").unwrap(),
        "pain\ndu lait\nbeurre\noeufs\n"
    );
    // Sélection : Maj+Gauche quatre fois prend « pain » depuis la fin,
    // la frappe le remplace. Échap, sur une autre ligne, n'y change rien.
    bench.chord(&[SHIFT], TAB);
    bench.tap(HOME);
    bench.tap(ENTER);
    for _ in 0..4 {
        bench.chord(&[SHIFT], LEFT);
    }
    bench.type_text("brioche");
    bench.tap(ENTER);
    bench.chord(&[SHIFT], TAB);
    bench.tap(DOWN);
    bench.tap(ENTER);
    bench.type_text(" jamais");
    bench.tap(ESCAPE);
    bench.chord(&[CTRL], S);
    s.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "corrige.txt").unwrap(),
        "brioche\ndu lait\nbeurre\noeufs\n"
    );
}

/// Ce que « Notes » ne peut pas tenir n'est pas ouvert, et le texte en
/// cours reste : un fichier de plus de 65 536 octets, de plus de 4096
/// lignes, un binaire, un texte qui porte un octet nul. Une ligne plus longue que le champ ne se corrige
/// pas (elle y serait coupée). Suppr dans le champ n'ôte pas de ligne.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, the_memory_files_keep_the_rules_of_a_file_system (tests/fichiers.rs) parcourt la lecture"
)]
fn notes_refuse_what_they_cannot_hold() {
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let long = "a".repeat(1025);
    {
        let mut fs = fs.borrow_mut();
        fs.write("gros.txt", &vec![b'a'; 65_537]).unwrap();
        fs.write("nul.txt", b"a\0b\n").unwrap();
        fs.write("lignes.txt", "x\n".repeat(4097).as_bytes())
            .unwrap();
        fs.write("long.txt", format!("{long}\nfin\n").as_bytes())
            .unwrap();
    }
    let mut s = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    bench.type_text("à moi");
    bench.tap(ENTER);
    for path in ["gros.txt", "lignes.txt", "silex.bin", "nul.txt"] {
        // Texte modifié : « Ne pas enregistrer », puis le chemin, refusé.
        bench.chord(&[CTRL], O);
        bench.tap(TAB);
        bench.tap(ENTER);
        bench.type_text(path);
        bench.tap(ENTER);
        bench.tap(ESCAPE);
    }
    bench.chord(&[CTRL, SHIFT], S);
    bench.type_text("reste.txt");
    bench.tap(ENTER);
    s.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "reste.txt").unwrap(), "à moi\n");

    // La première ligne de « long.txt » dépasse le champ : Entrée ne
    // l'y met pas, et ce qu'on tape devient une ligne neuve après elle.
    bench.chord(&[CTRL], O);
    bench.type_text("long.txt");
    bench.tap(ENTER);
    bench.chord(&[SHIFT], TAB);
    bench.tap(HOME);
    bench.tap(ENTER);
    // Le clavier est resté sur la liste : Tab le rend au champ.
    bench.tap(TAB);
    bench.type_text("x");
    bench.tap(ENTER);
    // Suppr dans le champ efface un caractère du champ, pas une ligne.
    bench.type_text("ab");
    bench.tap(DELETE);
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    s.run(&mut bench).unwrap();
    assert_eq!(
        content(&fs, "long.txt").unwrap(),
        format!("{long}\nx\nab\nfin\n")
    );
}

/// Le presse-papiers est celui du bureau : ce qu'on copie dans une
/// fenêtre de « Notes » se colle dans une autre.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600, polices et atlas entiers ; sur l'hôte ; sous Miri, apps::tests::the_shared_clipboard_carries_text_between_clients trace le même chemin"
)]
fn the_clipboard_is_shared_between_windows() {
    // Clavier français : « a » est sur la touche de « q » du clavier américain.
    const A: u8 = 0x14;
    const C: u8 = 0x06;
    const V: u8 = 0x19;
    let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
    let mut session = session(Some(&fs), &[NOTES]);
    let mut bench = Bench::sized(SMALL);
    session.run(&mut bench).unwrap();
    // Première fenêtre : un nom tapé dans la question de « Enregistrer »,
    // copié, puis la question abandonnée.
    bench.type_text("lait");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();
    bench.type_text("copie.txt");
    bench.chord(&[CTRL], A);
    bench.chord(&[CTRL], C);
    bench.tap(ESCAPE);
    session.run(&mut bench).unwrap();
    // Seconde fenêtre : le nom se colle.
    session.launch(NOTES).unwrap();
    session.run(&mut bench).unwrap();
    bench.type_text("pain");
    bench.tap(ENTER);
    bench.chord(&[CTRL], S);
    session.run(&mut bench).unwrap();
    bench.chord(&[CTRL], V);
    bench.tap(ENTER);
    session.run(&mut bench).unwrap();
    assert_eq!(content(&fs, "copie.txt").unwrap(), "pain\n");
}

/// Entrée tenue pose la question « remplacer ? » et n'y répond pas « oui »,
/// que la plateforme dise les relâchements ou rien du tout ; Tab puis Entrée
/// remplace.
#[test]
#[cfg_attr(
    miri,
    ignore = "bureau complet sur un écran de 800 × 600 ; sur l'hôte ; sous Miri, the_safe_answer_has_the_keyboard (jaspe-widgets) parcourt la même règle"
)]
fn a_held_enter_never_replaces_a_file() {
    for silent in [false, true] {
        let fs: Shared = Rc::new(RefCell::new(MemoryFiles::sample()));
        let before = content(&fs, "documents/courses.txt").unwrap();
        let mut session = session(Some(&fs), &[NOTES]);
        let mut bench = Bench::sized(SMALL);
        bench.silent = silent;
        bench.type_text("neuf");
        bench.tap(ENTER);
        bench.chord(&[CTRL, SHIFT], S);
        bench.type_text("documents/courses.txt");
        bench.hold(ENTER);
        session.run(&mut bench).unwrap();
        // Le bureau répète aussi, le clavier se taisant.
        for _ in 0..6 {
            bench.time.now += 500;
            session.run(&mut bench).unwrap();
        }
        assert_eq!(content(&fs, "documents/courses.txt").unwrap(), before);
        if silent {
            // Chaque Entrée non marquée a répondu « Annuler », ou reposé la
            // question : la dernière page est l'une des deux.
            bench.tap(ESCAPE);
            bench.chord(&[CTRL, SHIFT], S);
            bench.type_text("documents/courses.txt");
            bench.tap(ENTER);
        } else {
            bench.release(ENTER);
        }
        bench.tap(TAB);
        bench.tap(ENTER);
        session.run(&mut bench).unwrap();
        assert_eq!(content(&fs, "documents/courses.txt").unwrap(), "neuf\n");
    }
}
