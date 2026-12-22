//! Corpus de séquences réelles : ce qu'écrivent bash (readline), vim et
//! htop, et les couleurs 256 et 24 bits. Les flux viennent de captures
//! (`script -q`) de ces programmes dans un xterm de 80 × 24, raccourcies
//! à ce qui compte ; vttest exige un terminal interactif, ses écrans de
//! mouvements du curseur et de marges sont rejoués à la fin.

use jaspe_vt::{Attrs, Color, MouseMode, Term, TermEvent};

fn term(cols: usize, rows: usize) -> Term {
    Term::new(cols, rows, 100)
}

fn feed(t: &mut Term, bytes: &[u8]) {
    t.input(bytes);
}

/// Texte de l'écran, espaces de fin retirés.
fn screen(t: &Term) -> Vec<String> {
    t.text().iter().map(|l| l.trim_end().to_string()).collect()
}

// --- bash ---------------------------------------------------------------

/// Invite colorée de Debian (`PS1` par défaut avec couleur), titre de la
/// fenêtre, mode collage encadré, puis une ligne tapée et corrigée par
/// readline.
const BASH: &[u8] = b"\x1b[?2004h\x1b]0;seb@silex: ~\x07\x1b[01;32mseb@silex\x1b[00m:\x1b[01;34m~\x1b[00m$ ls -l\x08\x08\x08\x1b[K\x08\x08\x1b[Kecho \xc3\xa9t\xc3\xa9\r\n\x1b[?2004l\r\xc3\xa9t\xc3\xa9\r\n\x1b[?2004h\x1b]0;seb@silex: ~\x07\x1b[01;32mseb@silex\x1b[00m:\x1b[01;34m~\x1b[00m$ ";

#[test]
fn bash_prompt_title_colors_and_line_editing() {
    let mut t = term(40, 5);
    feed(&mut t, BASH);
    assert_eq!(
        screen(&t),
        ["seb@silex:~$ echo été", "été", "seb@silex:~$", "", ""]
    );
    assert_eq!(t.title(), "seb@silex: ~");
    assert!(t.modes().bracketed_paste);
    // « seb@silex » en vert gras, « ~ » en bleu gras, le reste par défaut.
    let line = t.grid().line(2);
    assert_eq!(line.get(0).style.fg, Color::Indexed(2));
    assert!(line.get(0).style.attrs.contains(Attrs::BOLD));
    assert_eq!(line.get(9).style.fg, Color::Default);
    assert_eq!(line.get(10).style.fg, Color::Indexed(4));
    assert_eq!(line.get(11).style.fg, Color::Default);
    assert!(!line.get(11).style.attrs.contains(Attrs::BOLD));
    assert_eq!((t.cursor().col, t.cursor().row), (13, 2));
    let events = t.drain_events();
    assert!(events.contains(&TermEvent::Title("seb@silex: ~".into())));
}

#[test]
fn bash_output_scrolls_into_history() {
    let mut t = term(20, 3);
    for i in 0..10 {
        feed(&mut t, format!("ligne {i}\r\n").as_bytes());
    }
    assert_eq!(screen(&t), ["ligne 8", "ligne 9", ""]);
    assert_eq!(t.scrollback().len(), 8);
    // La vue remonte dans l'historique, puis revient.
    t.scroll_display(3);
    assert_eq!(t.display_offset(), 3);
    let snap = t.snapshot();
    let first: String = snap.lines[0].cells().iter().map(|c| c.c).collect();
    assert_eq!(first.trim_end(), "ligne 5");
    t.scroll_display_to_bottom();
    assert_eq!(t.display_offset(), 0);
}

// --- vim ----------------------------------------------------------------

/// Démarrage de vim sur un fichier de trois lignes, puis `:q`.
const VIM_START: &[u8] = b"\x1b[?1049h\x1b[22;0;0t\x1b[>4;2m\x1b[?1h\x1b=\x1b[H\x1b[2J\x1b[?2004h\x1b[1;6r\x1b[?12h\x1b[?12l\x1b[22;2t\x1b[22;1t\x1b[27m\x1b[23m\x1b[29m\x1b[m\x1b[H\x1b[2J\x1b[?25l\x1b[6;1H\"notes.txt\" 3L, 20B\x1b[1;1Hpremi\xc3\xa8re\r\n\x1b[1mdeux\x1b[m\r\ntrois\r\n\x1b[94m~                   \x1b[5;1H~                   \x1b[m\x1b[6;23H1,1\x1b[11CTout\x1b[1;1H\x1b[?25h";
const VIM_QUIT: &[u8] = b"\x1b[?25l\x1b[6;1H\x1b[K\x1b[6;1H:q\r\x1b[?25h\x1b[?1l\x1b>\x1b[?2004l\x1b[?1049l\x1b[23;0;0t";

#[test]
fn vim_uses_the_alternate_screen_and_restores_the_shell() {
    let mut t = term(40, 6);
    feed(&mut t, b"$ vim notes.txt\r\n");
    feed(&mut t, VIM_START);
    assert!(t.modes().alt_screen);
    assert!(t.modes().app_cursor_keys);
    assert_eq!(
        screen(&t),
        [
            "première",
            "deux",
            "trois",
            "~",
            "~",
            "\"notes.txt\" 3L, 20B   1,1           Tout"
        ]
    );
    assert!(t.grid().line(1).get(0).style.attrs.contains(Attrs::BOLD));
    assert_eq!(t.grid().line(3).get(0).style.fg, Color::Indexed(12));
    assert_eq!((t.cursor().col, t.cursor().row), (0, 0));
    assert!(t.modes().cursor_visible);
    feed(&mut t, VIM_QUIT);
    assert!(!t.modes().alt_screen);
    assert!(!t.modes().app_cursor_keys);
    assert_eq!(screen(&t)[0], "$ vim notes.txt");
    assert_eq!((t.cursor().col, t.cursor().row), (0, 1));
}

// --- htop ---------------------------------------------------------------

/// Les premières lignes de htop : jauges en couleur, en-tête de tableau
/// sur fond cyan, une rangée choisie en inverse, suivi de la souris.
const HTOP: &[u8] = b"\x1b[?1049h\x1b[1;5r\x1b(B\x1b[m\x1b[4l\x1b[?7h\x1b[?1h\x1b=\x1b[?1000h\x1b[?1006h\x1b[39;49m\x1b[?25l\x1b[39;49m\x1b(B\x1b[m\x1b[H\x1b[2J\x1b[2d  \x1b[36m0\x1b[39m\x1b(B\x1b[0;1m[\x1b(B\x1b[0;32m||||\x1b[31m|\x1b[90m      \x1b[39m\x1b(B\x1b[0;1m 5.2%]\x1b[4;1H\x1b[30m\x1b[46m    PID USER      CPU%\x1b[K\r\n\x1b[30m\x1b[46m      1 root       0.0\x1b[39;49m\x1b(B\x1b[m\x1b[1;1H";

#[test]
fn htop_draws_meters_header_and_tracks_the_mouse() {
    let mut t = term(30, 5);
    feed(&mut t, HTOP);
    assert_eq!(
        screen(&t),
        [
            "",
            "  0[|||||       5.2%]",
            "",
            "    PID USER      CPU%",
            "      1 root       0.0"
        ]
    );
    let meter = t.grid().line(1);
    assert_eq!(meter.get(2).style.fg, Color::Indexed(6));
    assert!(meter.get(3).style.attrs.contains(Attrs::BOLD));
    assert_eq!(meter.get(4).style.fg, Color::Indexed(2));
    assert_eq!(meter.get(8).style.fg, Color::Indexed(1));
    // `\e[K` efface avec le fond courant : l'en-tête est cyan jusqu'au bord.
    let header = t.grid().line(3);
    assert_eq!(header.get(4).style.bg, Color::Indexed(6));
    assert_eq!(header.get(29).style.bg, Color::Indexed(6));
    assert_eq!(t.modes().mouse, MouseMode::Normal);
    assert!(t.modes().mouse_sgr);
    assert!(!t.modes().cursor_visible);
}

// --- couleurs -----------------------------------------------------------

#[test]
fn colors_256_and_24_bits_in_both_spellings() {
    let mut t = term(10, 1);
    feed(
        &mut t,
        b"\x1b[38;5;196ma\x1b[48;5;21mb\x1b[0;38;2;255;128;0mc\x1b[48;2;1;2;3md\x1b[m\x1b[38:5:46me\x1b[38:2::10:20:30mf\x1b[38:2:7:8:9mg\x1b[0;97;101mh\x1b[39;49mi",
    );
    let line = t.grid().line(0);
    let fg = |i: usize| line.get(i).style.fg;
    let bg = |i: usize| line.get(i).style.bg;
    assert_eq!(fg(0), Color::Indexed(196));
    assert_eq!((fg(1), bg(1)), (Color::Indexed(196), Color::Indexed(21)));
    assert_eq!((fg(2), bg(2)), (Color::Rgb(255, 128, 0), Color::Default));
    assert_eq!(bg(3), Color::Rgb(1, 2, 3));
    assert_eq!(fg(4), Color::Indexed(46));
    assert_eq!(fg(5), Color::Rgb(10, 20, 30));
    assert_eq!(fg(6), Color::Rgb(7, 8, 9));
    assert_eq!((fg(7), bg(7)), (Color::Indexed(15), Color::Indexed(9)));
    assert_eq!((fg(8), bg(8)), (Color::Default, Color::Default));
}

#[test]
fn every_256_color_index_is_kept() {
    let mut t = term(16, 16);
    for n in 0..=255u16 {
        feed(&mut t, format!("\x1b[38;5;{n}mx").as_bytes());
    }
    for n in 0..=255u8 {
        let i = usize::from(n);
        assert_eq!(
            t.grid().cell(i % 16, i / 16).style.fg,
            Color::Indexed(n),
            "{n}"
        );
    }
}

// --- vttest -------------------------------------------------------------

/// Écran 1 de vttest (mouvements du curseur) : cadre d'astérisques tracé
/// par CUP, CUF, CUB, CUU, CUD, IND, RI et NEL, puis un E qui remplit
/// l'intérieur par DECALN ; un bord bien tracé n'a pas de trou.
#[test]
fn vttest_cursor_movements_frame() {
    let (cols, rows) = (20, 8);
    let mut t = term(cols, rows);
    // DECALN : tout l'écran en « E ».
    feed(&mut t, b"\x1b#8");
    assert!(screen(&t).iter().all(|l| l == &"E".repeat(cols)));
    feed(&mut t, b"\x1b[H\x1b[2J");
    // Bords haut et bas par CUP et CUF.
    feed(&mut t, b"\x1b[1;1H*\x1b[1;20H*\x1b[8;1H*\x1b[8;20H*");
    feed(&mut t, b"\x1b[1;2H");
    for _ in 0..18 {
        feed(&mut t, b"*");
    }
    feed(&mut t, b"\x1b[8;2H******************");
    // Bord gauche par IND (ESC D) et bord droit par RI (ESC M).
    feed(&mut t, b"\x1b[2;1H");
    for _ in 0..6 {
        feed(&mut t, b"*\x08\x1bD");
    }
    feed(&mut t, b"\x1b[7;20H");
    for _ in 0..6 {
        // En dernière colonne, le curseur attend le retour à la ligne :
        // BS le mènerait à l'avant-dernière (comme xterm), CHA l'y garde.
        feed(&mut t, b"*\x1b[20G\x1bM");
    }
    let s = screen(&t);
    assert_eq!(s[0], "*".repeat(cols));
    assert_eq!(s[7], "*".repeat(cols));
    for row in &s[1..7] {
        assert_eq!(row, &format!("*{}*", " ".repeat(cols - 2)));
    }
    // CUU, CUD, CUF, CUB s'arrêtent aux bords sans les franchir.
    feed(&mut t, b"\x1b[4;4H\x1b[99A\x1b[99D");
    assert_eq!((t.cursor().col, t.cursor().row), (0, 0));
    feed(&mut t, b"\x1b[99B\x1b[99C");
    assert_eq!((t.cursor().col, t.cursor().row), (cols - 1, rows - 1));
}

/// Écran de vttest sur DECSTBM : une région au milieu défile seule, le
/// haut et le bas restent.
#[test]
fn vttest_scroll_region_keeps_the_margins() {
    let mut t = term(10, 6);
    feed(&mut t, b"haut\r\n1\r\n2\r\n3\r\n4\r\nbas");
    feed(&mut t, b"\x1b[2;5r\x1b[5;1H\n\n");
    assert_eq!(screen(&t), ["haut", "3", "4", "", "", "bas"]);
    feed(&mut t, b"\x1b[2;1H\x1bM");
    assert_eq!(screen(&t), ["haut", "", "3", "4", "", "bas"]);
    // Rien n'est parti dans l'historique : la région n'est pas l'écran.
    assert_eq!(t.scrollback().len(), 0);
}

/// Écran de vttest sur ICH, DCH, IL, DL et ECH.
#[test]
fn vttest_insert_and_delete() {
    let mut t = term(10, 3);
    feed(&mut t, b"abcdefgh\x1b[1;3H\x1b[2@");
    assert_eq!(screen(&t)[0], "ab  cdefgh");
    feed(&mut t, b"\x1b[3P");
    assert_eq!(screen(&t)[0], "abdefgh");
    feed(&mut t, b"\x1b[1;1H\x1b[3X");
    assert_eq!(screen(&t)[0], "   efgh");
    feed(&mut t, b"\x1b[2;1Hmilieu\x1b[3;1Hfin\x1b[2;1H\x1b[L");
    assert_eq!(screen(&t), ["   efgh", "", "milieu"]);
    feed(&mut t, b"\x1b[2M");
    assert_eq!(screen(&t), ["   efgh", "", ""]);
}

/// Réponses aux requêtes : position du curseur (DSR 6), attributs du
/// périphérique (DA).
#[test]
fn vttest_reports() {
    let mut t = term(10, 5);
    feed(&mut t, b"\x1b[3;7H\x1b[6n");
    assert_eq!(t.drain_responses(), b"\x1b[3;7R");
    feed(&mut t, b"\x1b[c");
    let da = t.drain_responses();
    assert!(da.starts_with(b"\x1b[?") && da.ends_with(b"c"), "{da:?}");
}

/// Tabulations : taquets par défaut toutes les huit colonnes, posés (HTS)
/// et retirés (TBC).
#[test]
fn vttest_tab_stops() {
    let mut t = term(30, 1);
    feed(&mut t, b"\ta\tb");
    assert_eq!(screen(&t)[0], "        a       b");
    feed(&mut t, b"\r\x1b[3g\x1b[5G\x1bH\r\tc");
    assert_eq!(t.cursor().col, 5);
}

/// Retour à la ligne automatique (DECAWM) : en marge, le caractère suivant
/// passe à la ligne ; sans DECAWM, il écrase la dernière colonne.
#[test]
fn vttest_autowrap() {
    let mut t = term(5, 2);
    feed(&mut t, b"abcdef");
    assert_eq!(screen(&t), ["abcde", "f"]);
    feed(&mut t, b"\x1b[H\x1b[2J\x1b[?7labcdef");
    assert_eq!(screen(&t), ["abcdf", ""]);
}
