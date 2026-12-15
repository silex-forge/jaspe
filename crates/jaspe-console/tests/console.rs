//! La grille de la console : écriture, défilement, historique, ANSI de
//! base, et ce qu'elle ignore sans se perdre.

use jaspe_console::{Cell, Ink, MAX_SIDE, MemoryPty, Pty, Screen};

fn rows(s: &Screen) -> Vec<String> {
    (0..s.size().1).map(|r| s.text(r)).collect()
}

/// Le texte s'écrit à la suite ; retour chariot, saut de ligne, retour
/// arrière et tabulation déplacent le curseur ; une ligne trop longue
/// continue sur la suivante.
#[test]
fn text_is_written_where_the_cursor_is() {
    let mut s = Screen::new(10, 3, 0);
    s.feed(b"ab\r\ncd");
    assert_eq!(rows(&s), ["ab", "cd", ""]);
    assert_eq!(s.cursor(), Some((2, 1)));
    // Le saut de ligne seul garde la colonne.
    s.feed(b"\nx");
    assert_eq!(rows(&s), ["ab", "cd", "  x"]);
    // Retour arrière : le caractère suivant recouvre ; il s'arrête au bord.
    s.feed(b"\x08\x08\x08\x08\x08yz");
    assert_eq!(s.text(2), "yzx");
    // Tabulation : à la prochaine colonne multiple de huit, sans sortir.
    s.feed(b"\rA\tB\tC");
    assert_eq!(s.text(2), "A       BC");
    assert_eq!(s.cursor(), Some((9, 2)));

    // Repli : le onzième caractère passe à la ligne.
    let mut s = Screen::new(4, 2, 0);
    s.feed(b"abcd");
    assert_eq!((rows(&s), s.cursor()), (vec!["abcd".into(), String::new()], Some((3, 0))));
    s.feed(b"e");
    assert_eq!(rows(&s), ["abcd", "e"]);
    assert_eq!(s.cursor(), Some((1, 1)));
}

/// En bas de la grille, tout monte d'une rangée ; ce qui sort par le haut
/// entre dans l'historique, borné ; la vue y remonte et en redescend.
#[test]
fn lines_scroll_into_a_bounded_history() {
    let mut s = Screen::new(8, 2, 3);
    for i in 1..=6 {
        s.feed(format!("l{i}\r\n").as_bytes());
    }
    // Six lignes et un curseur sur la septième, vide : cinq sont sorties,
    // trois sont gardées.
    assert_eq!(rows(&s), ["l6", ""]);
    assert_eq!(s.history(), 3);
    s.scroll(1);
    assert_eq!((rows(&s), s.scrolled()), (vec!["l5".into(), "l6".into()], 1));
    assert_eq!(s.cursor(), None, "le curseur est sous la vue");
    s.scroll(10);
    assert_eq!((rows(&s), s.scrolled()), (vec!["l3".into(), "l4".into()], 3));
    // Ce qui s'écrit pendant ce temps ne déplace pas la vue, tant que
    // l'historique n'est pas plein… il l'est : la vue glisse d'une ligne.
    s.feed(b"l7\r\n");
    assert_eq!(rows(&s), ["l4", "l5"]);
    s.scroll(-1);
    s.scroll(-1);
    assert_eq!(s.scrolled(), 1);
    s.scroll(-5);
    assert_eq!((rows(&s), s.scrolled()), (vec!["l7".into(), String::new()], 0));
    assert_eq!(s.cursor(), Some((0, 1)));

    // Historique pas encore plein : la vue remontée reste sur ses lignes.
    let mut s = Screen::new(8, 2, 10);
    s.feed(b"a\r\nb\r\nc\r\n");
    s.scroll(1);
    assert_eq!(rows(&s), ["b", "c"]);
    s.feed(b"d\r\n");
    assert_eq!(rows(&s), ["b", "c"]);

    // Sans historique, rien n'est gardé et la vue ne remonte pas.
    let mut s = Screen::new(8, 2, 0);
    s.feed(b"a\r\nb\r\nc");
    s.scroll(3);
    assert_eq!((s.history(), s.scrolled(), rows(&s)), (0, 0, vec!["b".into(), "c".into()]));
}

/// Déplacements du curseur et effacements.
#[test]
fn the_cursor_moves_and_erases() {
    let mut s = Screen::new(6, 3, 0);
    s.feed(b"abcdef\r\nghijkl\r\nmnopqr");
    // Position (rangée ; colonne), à partir de 1 ; sans paramètre : coin.
    s.feed(b"\x1b[2;3HX");
    assert_eq!(s.text(1), "ghXjkl");
    s.feed(b"\x1b[HY");
    assert_eq!(s.text(0), "Ybcdef");
    // Haut, bas, droite, gauche, bornés à la grille.
    s.feed(b"\x1b[9B\x1b[9CZ");
    assert_eq!(s.text(2), "mnopqZ");
    s.feed(b"\x1b[9A\x1b[9D\x1b[B\x1b[2CW");
    assert_eq!(s.text(1), "ghWjkl");
    // Effacer la ligne : après le curseur, avant, toute.
    s.feed(b"\x1b[2;4H\x1b[K");
    assert_eq!(s.text(1), "ghW");
    s.feed(b"\x1b[1;3H\x1b[1K");
    assert_eq!(s.text(0), "   def");
    s.feed(b"\x1b[3;1H\x1b[2K");
    assert_eq!(s.text(2), "");
    // Effacer l'écran : après, avant, tout.
    s.feed(b"\x1b[Habcdef\r\nghijkl\r\nmnopqr\x1b[2;3H\x1b[J");
    assert_eq!(rows(&s), ["abcdef", "gh", ""]);
    s.feed(b"\x1b[1J");
    assert_eq!(rows(&s), ["", "", ""]);
    s.feed(b"\x1b[Hab\x1b[2J");
    assert_eq!(rows(&s), ["", "", ""]);
    assert_eq!(s.cursor(), Some((2, 0)), "effacer ne déplace pas le curseur");
}

/// Couleurs et attributs : le crayon marque ce qui s'écrit ensuite.
#[test]
fn colours_mark_what_is_written_next() {
    let mut s = Screen::new(12, 1, 0);
    s.feed(b"a\x1b[31mb\x1b[1;44mc\x1b[7md\x1b[0me\x1b[92;103mf\x1b[39;49mg\x1b[1;7m\x1b[22;27mh\x1b[mi");
    let plain = Cell::default();
    let cells: Vec<Cell> = (0..9).map(|c| s.cell(c, 0).unwrap()).collect();
    assert_eq!(cells[0], Cell { ch: 'a', ..plain });
    assert_eq!(cells[1], Cell { ch: 'b', fg: Ink::Ansi(1), ..plain });
    assert_eq!(
        cells[2],
        Cell { ch: 'c', fg: Ink::Ansi(1), bg: Ink::Ansi(4), bold: true, ..plain }
    );
    assert!(cells[3].inverse && cells[3].bold);
    assert_eq!(cells[4], Cell { ch: 'e', ..plain });
    assert_eq!(
        cells[5],
        Cell { ch: 'f', fg: Ink::Ansi(10), bg: Ink::Ansi(11), ..plain }
    );
    assert_eq!(cells[6], Cell { ch: 'g', ..plain });
    assert_eq!(cells[7], Cell { ch: 'h', ..plain });
    assert_eq!(cells[8], Cell { ch: 'i', ..plain });
    // Effacer garde le fond du crayon.
    s.feed(b"\x1b[42m\x1b[2K");
    assert_eq!(s.cell(0, 0).unwrap(), Cell { bg: Ink::Ansi(2), ..plain });
    // Couleurs étendues : ignorées, sans que leurs paramètres soient pris
    // pour d'autres codes (le « 1 » n'est pas « gras », le « 7 » pas
    // « inversé »).
    s.feed(b"\x1b[0m\x1b[H\x1b[38;5;1mx\x1b[48;2;7;7;7my");
    assert_eq!(s.cell(0, 0).unwrap(), Cell { ch: 'x', ..plain });
    assert_eq!(s.cell(1, 0).unwrap(), Cell { ch: 'y', ..plain });
}

/// UTF-8 : un caractère par cellule, même coupé entre deux lectures ; une
/// suite invalide donne le caractère de remplacement, sans rien avaler.
#[test]
fn utf8_is_decoded_across_reads() {
    let mut s = Screen::new(10, 1, 0);
    let text = "é€😀".as_bytes();
    for byte in text {
        s.feed(&[*byte]);
    }
    assert_eq!(s.text(0), "é€😀");
    assert_eq!(s.cursor(), Some((3, 0)));
    s.feed(b"\r\x1b[2K\xC3A\xFF\xE2\x82");
    s.feed(b"B");
    assert_eq!(s.text(0), "\u{FFFD}A\u{FFFD}\u{FFFD}B");
}

/// Ce que la console ne connaît pas est avalé en entier : séquences
/// privées, titres (`OSC`), `ESC` suivi d'un octet, paramètres en trop,
/// nombres énormes ; le texte qui suit s'écrit normalement.
#[test]
fn unknown_sequences_are_swallowed_whole() {
    let mut s = Screen::new(20, 2, 0);
    s.feed(b"a\x1b[?25lb\x1b[?1049hc\x1b]0;un titre\x07d\x1b]2;autre\x1b\\e\x1b(Bf\x1b=g\x1b[5nh\x1b[1 qi");
    assert_eq!(s.text(0), "abcdefghi");
    // Une séquence privée qui finit par « m » ou « H » ne colore ni ne
    // déplace.
    s.feed(b"\x1b[>4;1m\x1b[?1;1Hj");
    assert_eq!(s.text(0), "abcdefghij");
    assert_eq!(s.cell(9, 0).unwrap(), Cell { ch: 'j', ..Cell::default() });
    // Paramètres en trop et nombres énormes : bornés, sans panique.
    s.feed(b"\x1b[1;2;3;4;5;6;7;8;9;10;11;31mk");
    assert_eq!(s.cell(10, 0).unwrap().ch, 'k');
    s.feed(b"\x1b[99999999999999999999;99999999999999999999Hz");
    assert_eq!(s.cursor(), Some((19, 1)));
    assert_eq!(s.text(1), "                   z");
    // Séquence coupée par un octet de commande : abandonnée, la suite se
    // lit.
    s.feed(b"\x1b[H\x1b[3\nok");
    assert_eq!(s.text(1).trim_start(), "ok                 z".trim_start());
    // Séquence coupée entre deux lectures.
    s.feed(b"\x1b[");
    s.feed(b"2");
    s.feed(b"K\rfin");
    assert_eq!(s.text(1), "fin");
}

/// Changer de taille garde le texte : coupé ou complété à droite, les
/// rangées du haut passant dans l'historique ; tailles bornées.
#[test]
fn resizing_keeps_the_text() {
    let mut s = Screen::new(6, 3, 5);
    s.feed(b"abcdef\r\nghijkl\r\nmn");
    s.resize(4, 2);
    assert_eq!(s.size(), (4, 2));
    assert_eq!(rows(&s), ["ghij", "mn"]);
    assert_eq!((s.history(), s.cursor()), (1, Some((2, 1))));
    s.scroll(1);
    assert_eq!(s.text(0), "abcd");
    s.scroll(-1);
    s.resize(8, 4);
    assert_eq!(rows(&s), ["ghij", "mn", "", ""]);
    s.feed(b"op");
    assert_eq!(s.text(1), "mnop");
    // Curseur en haut : les rangées du bas tombent, rien n'entre dans
    // l'historique.
    let mut s = Screen::new(4, 3, 5);
    s.feed(b"a");
    s.resize(4, 1);
    assert_eq!((rows(&s), s.history()), (vec![String::from("a")], 0));
    // Bornes.
    let s = Screen::new(0, 0, 0);
    assert_eq!(s.size(), (1, 1));
    let mut s = Screen::new(u16::MAX, 2, 0);
    assert_eq!(s.size(), (MAX_SIDE, 2));
    s.resize(3, u16::MAX);
    assert_eq!(s.size(), (3, MAX_SIDE));
    assert_eq!(s.cell(3, 0), None);
    assert_eq!(s.cell(0, MAX_SIDE), None);
}

/// La grille dit quand elle a changé.
#[test]
fn the_screen_says_when_it_changed() {
    let mut s = Screen::new(4, 2, 2);
    assert!(s.take_dirty(), "neuve : à dessiner");
    assert!(!s.take_dirty());
    s.feed(b"a");
    assert!(s.take_dirty());
    s.scroll(1);
    assert!(!s.take_dirty(), "rien à remonter : rien ne change");
    s.feed(b"\r\nb\r\nc");
    let _ = s.take_dirty();
    s.scroll(1);
    assert!(s.take_dirty());
    s.resize(4, 2);
    assert!(!s.take_dirty(), "même taille");
    s.resize(5, 2);
    assert!(s.take_dirty());
}

/// Le faux pseudo-terminal : ce que la console envoie est gardé, ce que
/// le programme écrit se lit par morceaux, un programme parti refuse.
#[test]
fn the_memory_pty_carries_bytes_both_ways() {
    let mut pty = MemoryPty::default();
    assert!(pty.write(b"ls\n"));
    assert_eq!(pty.sent, b"ls\n");
    pty.put(b"abcde");
    let mut buf = [0u8; 3];
    assert_eq!(pty.read(&mut buf), 3);
    assert_eq!(&buf, b"abc");
    assert_eq!(pty.read(&mut buf), 2);
    assert_eq!(&buf[..2], b"de");
    assert_eq!(pty.read(&mut buf), 0);
    pty.resize(80, 24);
    assert_eq!(pty.size, Some((80, 24)));
    pty.closed = true;
    assert!(!pty.write(b"x"));
    assert_eq!(pty.sent, b"ls\n");
}
