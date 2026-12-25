//! Tests du reflow : découpe, jonction et curseurs (les essais des bandes
//! d'image de rustty sont retirés avec les graphismes).

use super::*;
use crate::color::Color;

/// Une ligne de `cols` colonnes contenant `text` (ASCII).
fn line(text: &str, cols: usize, wrapped: bool) -> Line {
    let mut l = Line::new(cols);
    for (i, c) in text.chars().enumerate() {
        l.set(i, Cell::new(c, Default::default()));
    }
    l.wrapped = wrapped;
    l
}

fn texts(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.text().trim_end().to_string())
        .collect()
}

fn wraps(lines: &[Line]) -> Vec<bool> {
    lines.iter().map(|l| l.wrapped).collect()
}

#[test]
fn a_long_line_rewraps_narrower() {
    let (out, _) = reflow(vec![line("abcdefgh", 8, false)], &[], 3);
    assert_eq!(texts(&out), ["abc", "def", "gh"]);
    assert_eq!(wraps(&out), [true, true, false]);
    assert!(out.iter().all(|l| l.len() == 3));
}

#[test]
fn wrapped_lines_join_when_wider() {
    let input = vec![
        line("abc", 3, true),
        line("def", 3, true),
        line("g", 3, false),
    ];
    let (out, _) = reflow(input, &[], 10);
    assert_eq!(texts(&out), ["abcdefg"]);
    assert_eq!(wraps(&out), [false]);
}

#[test]
fn hard_line_breaks_are_kept() {
    let input = vec![
        line("ab", 4, false),
        line("", 4, false),
        line("cd", 4, false),
    ];
    let (out, _) = reflow(input, &[], 10);
    assert_eq!(texts(&out), ["ab", "", "cd"]);
}

#[test]
fn trailing_blanks_are_dropped() {
    let (out, _) = reflow(vec![line("ab", 10, false)], &[], 1);
    assert_eq!(
        texts(&out),
        ["a", "b"],
        "les 8 blancs de fin ne deviennent pas 8 lignes"
    );
}

#[test]
fn wide_char_never_splits() {
    let mut l = Line::new(4);
    l.set(0, Cell::new('a', Default::default()));
    let mut wide = Cell::new('漢', Default::default());
    wide.style.attrs.insert(Attrs::WIDE);
    let mut cont = Cell::new(' ', Default::default());
    cont.style.attrs.insert(Attrs::WIDE_CONTINUATION);
    l.set(1, wide);
    l.set(2, cont);
    l.set(3, Cell::new('b', Default::default()));
    let (out, _) = reflow(vec![l], &[], 2);
    assert_eq!(
        texts(&out),
        ["a", "漢", "b"],
        "le caractère large passe entier à la ligne suivante"
    );
    assert!(out[1].get(0).is_wide() && out[1].get(1).is_wide_continuation());
    assert!(out[0].wrapped && out[1].wrapped && !out[2].wrapped);
}

#[test]
fn width_one_keeps_every_char() {
    let (out, _) = reflow(vec![line("xyz", 3, false)], &[], 1);
    assert_eq!(texts(&out), ["x", "y", "z"]);
}

#[test]
fn cursor_follows_its_character() {
    let input = vec![line("abcdef", 6, true), line("gh", 6, false)];
    let (out, cursor) = reflow(input.clone(), &[(1, 1)], 4);
    assert_eq!(texts(&out), ["abcd", "efgh"]);
    assert_eq!(cursor, [Some((1, 3))], "sur le h");
    let (_, after_end) = reflow(input, &[(1, 2)], 4);
    assert_eq!(
        after_end,
        [Some((1, 4))],
        "après le dernier caractère, colonne = largeur"
    );
}

#[test]
fn blanks_before_the_cursor_are_kept() {
    let (out, cursor) = reflow(vec![line("$", 10, false)], &[(0, 2)], 5);
    assert_eq!(cursor, [Some((0, 2))], "l'espace après l'invite reste");
    assert_eq!(texts(&out), ["$"]);
}

#[test]
fn empty_input_is_empty() {
    let (out, cursor) = reflow(Vec::new(), &[], 5);
    assert!(out.is_empty());
    assert!(cursor.is_empty());
}

#[test]
fn painted_tails_are_kept_and_not_multiplied() {
    let mut red = Cell::default();
    red.style.bg = Color::Indexed(1);
    let l = Line::filled(20, red);
    let (out, _) = reflow(vec![l.clone()], &[], 10);
    assert_eq!(
        texts(&out),
        ["", ""],
        "le fond coloré se voit : il est gardé"
    );
    assert!(out.iter().all(|l| l.cells().iter().all(|c| *c == red)));
    let mut wrapped = l;
    wrapped.wrapped = true;
    let (out, _) = reflow(vec![wrapped, line("x", 20, false)], &[], 10);
    assert_eq!(
        texts(&out),
        ["", "", "x"],
        "chemin lent : le même nombre de rangées, aucune de plus"
    );
}

#[test]
fn a_wide_continuation_is_never_a_blank() {
    let mut l = line("a", 10, false);
    let mut wide = Cell::new('漢', Default::default());
    wide.style.attrs.insert(Attrs::WIDE);
    let mut cont = Cell::new(' ', Default::default());
    cont.style.attrs.insert(Attrs::WIDE_CONTINUATION);
    l.set(8, wide);
    l.set(9, cont);
    let (out, _) = reflow(vec![l], &[], 9);
    assert_eq!(
        out.len(),
        2,
        "le caractère large ne tient plus : il passe à la ligne"
    );
    assert!(out[1].get(0).is_wide() && out[1].get(1).is_wide_continuation());
}

#[test]
fn only_the_first_cursor_keeps_trailing_blanks() {
    // Le premier curseur est le curseur vivant ; un curseur sauvegardé dans la
    // queue blanche ou au-delà de la ligne n'y retient aucun blanc.
    let (out, moved) = reflow(vec![line("ab", 10, false)], &[(0, 1), (0, 5), (0, 12)], 3);
    assert_eq!(texts(&out), ["ab"], "la queue n'est pas multipliée");
    assert_eq!(moved, [Some((0, 1)), Some((0, 2)), Some((0, 2))]);
}

#[test]
fn a_cursor_on_a_missing_row_maps_to_none() {
    let (out, moved) = reflow(vec![line("ab", 4, false)], &[(0, 1), (5, 0)], 4);
    assert_eq!(texts(&out), ["ab"]);
    assert_eq!(moved, [Some((0, 1)), None]);
}

#[test]
fn combining_marks_follow_their_cell_through_reflow() {
    let mut l = Line::new(6);
    for (c, ch) in "abcde".chars().enumerate() {
        l.set(c, Cell::new(ch, Default::default()));
    }
    l.push_zerowidth(3, '\u{301}');
    let (out, _) = reflow(vec![l], &[], 3);
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[1].zerowidth(0),
        Some("\u{301}"),
        "le d et son accent passent sur la 2e ligne"
    );
    assert_eq!(out[0].zerowidth(3), None);
}

/// Une ligne logique plus longue que ce qui en est tenu à la fois est rendue
/// par morceaux : même découpe, mêmes combinants, mêmes curseurs qu'entière.
#[test]
fn an_endless_line_is_laid_out_in_pieces() {
    endless(false);
}

/// De même quand ses cellules portent des accents combinants.
#[test]
fn an_endless_line_keeps_its_accents() {
    endless(true);
}

fn endless(accents: bool) {
    let rows = LOGICAL_CELLS / 40 + 60;
    let expected = |c: usize| char::from(b'a' + u8::try_from(c % 23).unwrap());
    let input: Vec<Line> = (0..rows)
        .map(|r| {
            let mut l = Line::new(40);
            for c in 0..40 {
                l.set(c, Cell::new(expected(r * 40 + c), Default::default()));
            }
            if accents {
                l.push_zerowidth(5, '\u{301}');
            }
            l.wrapped = r + 1 < rows;
            l
        })
        .collect();
    let cells = rows * 40;
    let at = [(rows - 1, 39), (0, 3), (rows / 2, 7), (rows - 40, 0)];
    let (out, moved) = reflow(input, &at, 37);
    assert_eq!(out.len(), cells.div_ceil(37));
    for (i, l) in out.iter().enumerate() {
        assert_eq!(l.wrapped, i + 1 < out.len());
        for c in 0..37.min(cells - i * 37) {
            let k = i * 37 + c;
            assert_eq!(l.get(c).c, expected(k));
            assert_eq!(l.zerowidth(c).is_some(), accents && k % 40 == 5);
        }
    }
    for (&(r, c), to) in at.iter().zip(moved) {
        let k = r * 40 + c;
        assert_eq!(to, Some((k / 37, k % 37)));
    }
}

/// Un caractère large à cheval sur deux morceaux ne se perd ni ne se coupe.
#[test]
fn an_endless_line_of_wide_characters_keeps_them_all() {
    let rows = LOGICAL_CELLS / 10 + 30;
    let input: Vec<Line> = (0..rows)
        .map(|r| {
            let mut l = Line::new(20);
            for c in (0..20).step_by(2) {
                let mut cell = Cell::new('漢', Default::default());
                cell.style.attrs.insert(Attrs::WIDE);
                l.set(c, cell);
                cell.style.attrs.remove(Attrs::WIDE);
                cell.style.attrs.insert(Attrs::WIDE_CONTINUATION);
                l.set(c + 1, cell);
            }
            l.wrapped = r + 1 < rows;
            l
        })
        .collect();
    let (out, _) = reflow(input, &[], 7);
    let (last, full) = out.split_last().unwrap();
    assert!(full.iter().all(|l| l.wrapped && l.text() == "漢漢漢 "));
    assert!(!last.wrapped);
    let count: usize = out.iter().map(|l| l.text().matches('漢').count()).sum();
    assert_eq!(count, rows * 10);
}
