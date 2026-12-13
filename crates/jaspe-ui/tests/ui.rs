//! Cœur des widgets : identités, routage, focus, états, dégâts minimaux,
//! rendu partiel égal au rendu entier, bandes sur plusieurs fils,
//! régime établi sans allocation, budget.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use jaspe_geom::{Fixed, Point, Rect, Region, Size};
use jaspe_icons::IconCache;
use jaspe_raster::Surface;
use jaspe_testkit::Rng;
use jaspe_text::{Font, GlyphCache, Work};
use jaspe_theme::{Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{
    ActionKind, Axis, Button, Content, Dim, Dir, DisplayList, Event, EventCx, Fonts, Input, Item,
    Key, Kind, MemoryClipboard, Mods, PaintCx, Reply, Resources, Role, Space, Style, TextId,
    TextStyle, Ui, UiError, Widget, WidgetId, click, press,
};

const ATKINSON: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
const MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono[wght].ttf");

fn px(v: i32) -> Fixed {
    Fixed::from_int(v)
}

/// Widget d'essai : un pavé à pans, coloré selon l'état, avec un libellé
/// facultatif ; consomme les touches de `eats`.
#[derive(Default)]
struct Probe {
    label: Option<TextId>,
    eats: Option<Key>,
    focusable: bool,
    /// Sans fond : seul le libellé est dessiné.
    bare: bool,
    clicks: u32,
    keys: u32,
    moves: u32,
}

impl Probe {
    fn focusable() -> Self {
        Self {
            focusable: true,
            ..Self::default()
        }
    }
}

impl Widget for Probe {
    fn role(&self) -> Role {
        Role::Button
    }

    fn focusable(&self) -> bool {
        self.focusable
    }

    fn interactive(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, cx: &mut EventCx<'_, '_, '_>) -> Reply {
        match *event {
            Event::PointerUp { inside: true, .. } => {
                self.clicks += 1;
                cx.emit(ActionKind::Activated);
                Reply::HANDLED
            }
            Event::PointerMove { .. } => {
                self.moves += 1;
                Reply::IGNORED
            }
            Event::Key(k, _) if Some(k) == self.eats => {
                self.keys += 1;
                Reply::HANDLED
            }
            _ => Reply::IGNORED,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let s = cx.state();
        let fill = if s.disabled {
            Token::Surface
        } else if s.pressed {
            Token::Accent
        } else if s.hovered {
            Token::Survol
        } else {
            Token::Champ
        };
        let r = cx.rect();
        if !self.bare {
            out.push(Item::Pan {
                rect: r,
                pan: 2,
                color: fill,
            });
        }
        if s.focus_visible {
            out.push(Item::PanRing {
                rect: r,
                pan: 2,
                width: 2,
                color: Token::Focus,
            });
        }
        if let Some(t) = self.label {
            let w = Some(px(r.width() as i32));
            cx.text(out, t, r.origin(), w, 1, Token::Texte);
        }
    }

    fn name(&self) -> Option<TextId> {
        self.label
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.extend(self.label);
    }
}

fn fonts() -> (Vec<Font<'static>>, Vec<Font<'static>>) {
    let f = Font::parse(ATKINSON).unwrap();
    (vec![f.with_weight(400)], vec![f.with_weight(600)])
}

fn cell() -> Style {
    Style {
        width: Dim::Px(px(40)),
        height: Dim::Px(px(32)),
        ..Style::new(Kind::Leaf(Content::Fixed {
            width: px(40),
            height: px(32),
        }))
    }
}

/// Grille de `n` × `n` pavés de 40 × 32 séparés de 8 px, dans une racine
/// verticale de 8 px de marge.
fn grid<'f>(
    f: &'f (Vec<Font<'static>>, Vec<Font<'static>>),
    n: u16,
) -> (Ui<'f, 'static>, Vec<WidgetId>) {
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.padding = jaspe_ui::Edges::all(Space::S);
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut gs = Style::new(Kind::Grid { columns: n });
    gs.gap = Space::S;
    gs.width = Dim::Px(px(i32::from(n) * 48 - 8));
    let g = ui.add(ui.root(), gs, jaspe_ui::Group::default()).unwrap();
    let ids = (0..n * n)
        .map(|_| ui.add(g, cell(), Probe::focusable()).unwrap())
        .collect();
    (ui, ids)
}

fn center(r: Rect) -> Point {
    Point::new(
        r.x0() + r.width() as i32 / 2,
        r.y0() + r.height() as i32 / 2,
    )
}

fn frame(ui: &mut Ui<'_, '_>, w: u32, h: u32) -> jaspe_ui::FrameStats {
    let mut work = ui.default_work();
    ui.frame(Size::new(w, h), &mut work).unwrap()
}

fn send(ui: &mut Ui<'_, '_>, input: Input) {
    let mut work = ui.default_work();
    ui.dispatch(input, &mut MemoryClipboard::default(), &mut work)
        .unwrap();
}

/// Rendu entier (thème clair) ; aucun texte ne doit manquer.
fn render_all(ui: &Ui<'_, '_>, s: &mut Surface) {
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, s.width() as i32, s.height() as i32));
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 16);
    let mut res = Resources {
        palette: app_palette(Scheme::DEFAULT, Theme::Light),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    assert_eq!(
        ui.render(&mut s.canvas(), Point::ORIGIN, &region, &mut res),
        0
    );
    assert_eq!(ui.missing_texts(), 0);
}

#[test]
fn ids_are_generational() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    let old = ids[1];
    ui.remove(old).unwrap();
    assert!(!ui.contains(old));
    assert_eq!(ui.remove(old), Err(UiError::UnknownWidget));
    let parent = ui.parent(ids[0]).unwrap();
    let new = ui.add(parent, cell(), Probe::default()).unwrap();
    assert!(ui.contains(new));
    assert!(
        !ui.contains(old),
        "la case réutilisée ne ressuscite pas l'ancien identifiant"
    );
    assert_ne!(new, old);
    assert_eq!(ui.remove(ui.root()), Err(UiError::UnknownWidget));
}

#[test]
fn unchanged_frame_paints_nothing() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 3);
    let first = frame(&mut ui, 200, 200);
    assert!(first.laid_out);
    assert_eq!(first.painted, 11);
    let d = ui.take_damage();
    assert_eq!(d.bounds(), Rect::from_ltrb(0, 0, 200, 200));
    let again = frame(&mut ui, 200, 200);
    assert_eq!(again, jaspe_ui::FrameStats::default());
    assert!(ui.take_damage().is_empty());
    // Redessiné sans changement : liste identique, aucun dégât.
    ui.repaint(ids[4]).unwrap();
    assert_eq!(frame(&mut ui, 200, 200).painted, 1);
    assert!(
        ui.take_damage().is_empty(),
        "liste identique : rien d'abîmé"
    );
}

/// C1 (relecture 2), à la cause : une mesure à d'autres largeurs (ce que
/// fait la mise en page d'un texte replié) ne retire pas au rendu la mise
/// en forme qu'il dessine. Jusqu'à 0.21.1, le magasin n'en gardait
/// qu'une : le texte disparaissait de l'écran, en silence.
#[test]
fn measuring_a_text_keeps_the_shaping_the_render_draws() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let t = ui
        .add_text(b"Ouvrir le dossier", TextStyle::user(font::CORPS), 1)
        .unwrap();
    let root = ui.root();
    let mut st = cell();
    st.width = Dim::Px(px(120));
    ui.add(
        root,
        st,
        Probe {
            label: Some(t),
            bare: true,
            ..Probe::default()
        },
    )
    .unwrap();
    frame(&mut ui, 160, 40);
    let mut s0 = Surface::new(160, 40, jaspe_raster::Color::from_argb(0xFF00_FF00)).unwrap();
    render_all(&ui, &mut s0);
    for w in [37, 80, 119, 121, 400] {
        let mut work = Work::new(1 << 20);
        let p = ui
            .texts_mut()
            .paragraph(t, Some(px(w)), 3, &mut work)
            .unwrap();
        assert!(p.is_ok());
        let mut s = Surface::new(160, 40, jaspe_raster::Color::from_argb(0xFF00_FF00)).unwrap();
        // render_all exige que tout texte des listes gardées soit trouvé.
        render_all(&ui, &mut s);
        assert_eq!(s.data(), s0.data(), "mesuré à {w} px");
    }
}

/// Le texte `s` dans un widget : son emprise contient chaque pixel que son
/// paragraphe peint seul, et le rendu rogné à l'emprise est le même.
fn assert_ink_covers(
    f: &(Vec<Font<'static>>, Vec<Font<'static>>),
    s: &str,
    kind: jaspe_theme::font::Type,
    k: usize,
) {
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.padding = jaspe_ui::Edges::all(Space::L);
    root.align = jaspe_ui::Align::Start;
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, root).unwrap();
    let t = ui.add_text(s.as_bytes(), TextStyle::user(kind), 1).unwrap();
    let root = ui.root();
    let mut st = cell();
    st.width = Dim::Px(px(160));
    let id = ui
        .add(
            root,
            st,
            Probe {
                label: Some(t),
                bare: true,
                ..Probe::default()
            },
        )
        .unwrap();
    frame(&mut ui, 240, 120);
    let b = ui.bounds(id).unwrap();
    let Some(&Item::Text {
        origin,
        width,
        lines,
        ..
    }) = ui
        .display_list(id)
        .unwrap()
        .items()
        .iter()
        .find(|i| matches!(i, Item::Text { .. }))
    else {
        panic!("pas de texte");
    };
    let pal = app_palette(Scheme::DEFAULT, Theme::Light);
    let color = |t: Token| jaspe_raster::Color::from_argb(pal.get(t).argb());
    // Paragraphe seul, sans rognage, sur le fond.
    let mut alone = Surface::new(240, 120, color(Token::Surface)).unwrap();
    let bg = alone.pixel(0, 0);
    let stack = if kind.weight >= 600 { &f.1 } else { &f.0 };
    let mut glyphs = GlyphCache::new(1 << 20);
    ui.texts()
        .cached(t, width, lines)
        .unwrap()
        .draw(
            stack,
            &mut glyphs,
            0,
            &mut alone.canvas(),
            origin,
            color(Token::Texte),
            color(Token::TexteDoux),
        )
        .unwrap();
    // Le rendu de l'interface (rogné à l'emprise) est le même.
    let mut rendered = Surface::new(240, 120, color(Token::Surface)).unwrap();
    render_all(&ui, &mut rendered);
    assert!(
        rendered.data() == alone.data(),
        "texte {k} : le rognage à l'emprise coupe de l'encre"
    );
    let mut painted = 0;
    for y in 0..120 {
        for x in 0..240 {
            if alone.pixel(x, y) != bg {
                painted += 1;
                assert!(
                    b.contains(Point::new(x, y)),
                    "texte {k} : pixel ({x}, {y}) hors de l'emprise {b:?}"
                );
            }
        }
    }
    assert!(painted > 0, "texte {k} : rien de peint");
}

/// Mémoire d'encre d'un paragraphe : deux glyphes de même numéro venus de
/// deux polices de la pile (le second par repli) gardent chacun leur
/// encre. La paire est cherchée : un caractère d'Atkinson et un caractère
/// que seule JetBrains Mono porte, au même numéro de glyphe.
#[test]
fn fallback_glyphs_keep_their_own_ink() {
    let a = Font::parse(ATKINSON).unwrap();
    let m = Font::parse(MONO).unwrap();
    let mut by_glyph = std::collections::BTreeMap::new();
    for c in (0x21u32..0x3000).filter_map(char::from_u32) {
        if let Some(g) = a.glyph_index(c) {
            by_glyph.entry(g.0).or_insert(c);
        }
    }
    let pairs: Vec<(char, char)> = (0x80u32..0x3000)
        .filter_map(char::from_u32)
        .filter(|&c| a.glyph_index(c).is_none())
        .filter_map(|c| Some((*by_glyph.get(&m.glyph_index(c)?.0)?, c)))
        .take(if cfg!(miri) { 1 } else { 4 })
        .collect();
    assert!(!pairs.is_empty(), "aucune paire de même numéro");
    let f = (
        vec![a.with_weight(400), m.with_weight(400)],
        vec![a.with_weight(600), m.with_weight(600)],
    );
    for (k, (ca, cm)) in pairs.into_iter().enumerate() {
        assert_ink_covers(&f, &format!("{ca}{cm}"), font::TITRE, k);
    }
}

/// Remettre un texte en page à une autre largeur reprend sa mise en forme
/// (`Paragraph::rewrap`) au lieu de la refaire : même paragraphe qu'une
/// mise en forme neuve, compté dans `rewrapped`. Un texte de droite à
/// gauche est refait en entier.
#[test]
fn a_new_width_reuses_the_shaping() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let long = b"Un libell\xc3\xa9 assez long pour passer \xc3\xa0 la ligne";
    let t = ui.add_text(long, TextStyle::user(font::CORPS), 0).unwrap();
    let r = ui
        .add_text("שלום עולם".as_bytes(), TextStyle::user(font::CORPS), 0)
        .unwrap();
    let mut work = Work::new(1 << 20);
    let store = ui.texts_mut();
    store.paragraph(t, None, 0, &mut work).unwrap().unwrap();
    store.paragraph(r, None, 0, &mut work).unwrap().unwrap();
    let before = (store.shaped(), store.rewrapped());
    let p = format!(
        "{:?}",
        store
            .paragraph(t, Some(px(90)), 2, &mut work)
            .unwrap()
            .unwrap()
    );
    assert_eq!(store.rewrapped(), before.1 + 1);
    let mut l = jaspe_text::Layout::new(font::CORPS.line_height as i32);
    l.max_width = Some(px(90));
    l.max_lines = Some(2);
    let fresh = jaspe_text::Paragraph::new(
        &f.0,
        long,
        &jaspe_text::Style::new(font::CORPS.size as i32),
        &l,
    );
    assert_eq!(p, format!("{fresh:?}"));
    store
        .paragraph(r, Some(px(30)), 0, &mut work)
        .unwrap()
        .unwrap();
    assert_eq!(store.rewrapped(), before.1 + 1, "droite-à-gauche : refait");
    assert_eq!(store.shaped(), before.0 + 2);
}

/// Textes dont l'encre sort de la boîte des lignes : marques empilées
/// au-dessus et au-dessous, approches négatives, glyphe manquant.
const INKY: [&str; 6] = [
    "Za\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}",
    "fjord ffi",
    "q\u{323}\u{323}\u{323}\u{323}\u{323}y",
    "Ţ\u{308}\u{308}\u{301}",
    "x\u{e000}y",
    "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5b8}\u{5b8}",
];

#[test]
fn text_bounds_contain_every_painted_pixel() {
    // L'encre d'un glyphe peut sortir de sa chasse et de sa ligne
    // (approches négatives, marques empilées) : l'emprise d'un texte est
    // son encre réelle, et le rendu, rogné à cette emprise, ne coupe
    // aucun pixel que le paragraphe peint seul, sans rognage.
    let f = fonts();
    // Sous Miri, les marques empilées en corps seulement (chaque texte
    // rastérise ses glyphes deux fois) ; tout sur l'hôte.
    let (inky, kinds): (&[&str], &[_]) = if cfg!(miri) {
        (&INKY[..1], &[font::CORPS])
    } else {
        (&INKY, &[font::CORPS, font::TITRE])
    };
    for (k, s) in inky.iter().enumerate() {
        for &kind in kinds {
            assert_ink_covers(&f, s, kind, k);
        }
    }
}

#[test]
fn hover_damages_only_the_hovered_widget() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 3);
    frame(&mut ui, 200, 200);
    ui.take_damage();
    let r = ui.rect(ids[4]).unwrap();
    assert_eq!(r, Rect::from_ltrb(56, 48, 96, 80));
    send(&mut ui, Input::PointerMove(center(r)));
    assert!(ui.state(ids[4]).unwrap().hovered);
    let st = frame(&mut ui, 200, 200);
    assert_eq!((st.painted, st.changed, st.laid_out), (1, 1, false));
    let d = ui.take_damage();
    assert_eq!(d.rects(), &[r], "seul le pavé survolé est abîmé");
    // Bouger dans le même pavé ne change rien.
    send(&mut ui, Input::PointerMove(center(r).offset(3, 1)));
    assert_eq!(frame(&mut ui, 200, 200).painted, 0);
    assert!(ui.take_damage().is_empty());
    // Passer au voisin : les deux pavés, rien d'autre.
    let r5 = ui.rect(ids[5]).unwrap();
    send(&mut ui, Input::PointerMove(center(r5)));
    frame(&mut ui, 200, 200);
    let d = ui.take_damage();
    assert_eq!(d.bounds(), r.union(&r5));
    let area: u64 = d.rects().iter().map(Rect::area).sum();
    assert_eq!(
        area,
        r.area() + r5.area(),
        "aucun pixel entre les deux pavés"
    );
    send(&mut ui, Input::PointerLeave);
    frame(&mut ui, 200, 200);
    assert_eq!(ui.take_damage().rects(), &[r5]);
}

#[test]
fn click_activates_and_capture_holds() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    frame(&mut ui, 200, 200);
    let a = center(ui.rect(ids[0]).unwrap());
    let b = center(ui.rect(ids[1]).unwrap());
    send(&mut ui, Input::PointerMove(a));
    send(&mut ui, Input::PointerDown(a, Button::Primary));
    assert_eq!(ui.captured(), Some(ids[0]));
    assert!(ui.state(ids[0]).unwrap().pressed);
    // Sortie pendant la capture : plus pressé, le voisin n'est pas survolé.
    let moves = ui.get::<Probe>(ids[0]).unwrap().moves;
    send(&mut ui, Input::PointerMove(b));
    assert!(!ui.state(ids[0]).unwrap().pressed);
    assert!(!ui.state(ids[1]).unwrap().hovered);
    // Les déplacements vont au widget capturé, pas à celui du dessous.
    assert_eq!(ui.get::<Probe>(ids[0]).unwrap().moves, moves + 1);
    assert_eq!(ui.get::<Probe>(ids[1]).unwrap().moves, 0);
    send(&mut ui, Input::PointerUp(b, Button::Primary));
    assert_eq!(ui.captured(), None);
    assert_eq!(
        ui.drain_actions().count(),
        0,
        "relâché ailleurs : pas de clic"
    );
    assert!(ui.state(ids[1]).unwrap().hovered);
    let mut work = ui.default_work();
    click(&mut ui, a, &mut MemoryClipboard::default(), &mut work).unwrap();
    let actions: Vec<_> = ui.drain_actions().collect();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, ids[0]);
    assert_eq!(actions[0].kind, ActionKind::Activated);
    assert_eq!(ui.get::<Probe>(ids[0]).unwrap().clicks, 1);
    // Le clic au pointeur donne le focus sans anneau.
    let s = ui.state(ids[0]).unwrap();
    assert!(s.focused && !s.focus_visible);
}

#[test]
fn keys_bubble_to_ancestors() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let outer = ui
        .add(
            ui.root(),
            Style::new(Kind::Stack(Axis::Vertical)),
            Probe {
                eats: Some(Key::Escape),
                ..Probe::default()
            },
        )
        .unwrap();
    let inner = ui.add(outer, cell(), Probe::focusable()).unwrap();
    frame(&mut ui, 100, 100);
    let mut work = ui.default_work();
    ui.set_focus(Some(inner), true, &mut work).unwrap();
    send(&mut ui, Input::KeyDown(Key::Escape, Mods::NONE));
    assert_eq!(
        ui.get::<Probe>(outer).unwrap().keys,
        1,
        "remontée au parent"
    );
    assert_eq!(ui.get::<Probe>(inner).unwrap().keys, 0);
}

/// Pile de groupes emboîtés : [a, [b, c(inactif), [d]], e].
#[test]
fn tab_order_follows_the_tree_and_skips_disabled() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Horizontal))).unwrap();
    let root = ui.root();
    let row = || Style::new(Kind::Stack(Axis::Horizontal));
    let a = ui.add(root, cell(), Probe::focusable()).unwrap();
    let g = ui.add(root, row(), jaspe_ui::Group::default()).unwrap();
    let b = ui.add(g, cell(), Probe::focusable()).unwrap();
    let c = ui.add(g, cell(), Probe::focusable()).unwrap();
    let g2 = ui.add(g, row(), jaspe_ui::Group::default()).unwrap();
    let d = ui.add(g2, cell(), Probe::focusable()).unwrap();
    let e = ui.add(root, cell(), Probe::focusable()).unwrap();
    ui.set_disabled(c, true).unwrap();
    frame(&mut ui, 400, 40);
    let mut seen = vec![];
    for _ in 0..5 {
        send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
        seen.push(ui.focused().unwrap());
    }
    assert_eq!(seen, [a, b, d, e, a]);
    let s = ui.state(a).unwrap();
    assert!(
        s.focused && s.focus_visible,
        "focus au clavier : anneau visible"
    );
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    assert_eq!(ui.focused(), Some(e));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    assert_eq!(ui.focused(), Some(d));
    // Même ordre en droite-à-gauche.
    ui.set_direction(Dir::Rtl);
    frame(&mut ui, 400, 40);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(ui.focused(), Some(e));
    // Rendre inactif le groupe : son sous-arbre perd le focus et n'est plus
    // dans l'ordre.
    let mut work = ui.default_work();
    ui.set_focus(Some(d), true, &mut work).unwrap();
    ui.set_disabled(g, true).unwrap();
    assert_eq!(ui.focused(), None);
    assert!(ui.state(d).unwrap().disabled);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(ui.focused(), Some(a));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    assert_eq!(ui.focused(), Some(e));
}

#[test]
fn rtl_mirrors_geometry_not_order() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 3);
    frame(&mut ui, 200, 200);
    let ltr: Vec<Rect> = ids.iter().map(|&i| ui.rect(i).unwrap()).collect();
    ui.set_direction(Dir::Rtl);
    let st = frame(&mut ui, 200, 200);
    assert!(!st.laid_out, "le miroir ne remet rien en page");
    for (i, &id) in ids.iter().enumerate() {
        let r = ui.rect(id).unwrap();
        assert_eq!(r, ltr[i].mirror_x(&Rect::from_ltrb(0, 0, 200, 200)));
    }
    // Le pointeur suit le miroir.
    let c = center(ui.rect(ids[0]).unwrap());
    send(&mut ui, Input::PointerMove(c));
    assert_eq!(ui.hovered(), Some(ids[0]));
}

/// Zone défilante de 100 px de haut, dix lignes de 32 px.
fn scroller<'f>(
    f: &'f (Vec<Font<'static>>, Vec<Font<'static>>),
) -> (Ui<'f, 'static>, WidgetId, Vec<WidgetId>) {
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Vertical));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut s = Style::new(Kind::Stack(Axis::Vertical));
    s.scroll = true;
    s.height = Dim::Px(px(100));
    s.width = Dim::Px(px(40));
    let area = ui.add(ui.root(), s, jaspe_ui::Group::default()).unwrap();
    let rows = (0..10)
        .map(|_| ui.add(area, cell(), Probe::focusable()).unwrap())
        .collect();
    (ui, area, rows)
}

#[test]
fn wheel_scrolls_the_nearest_scroll_area_with_bounded_damage() {
    let f = fonts();
    let (mut ui, area, rows) = scroller(&f);
    frame(&mut ui, 100, 200);
    ui.take_damage();
    let at = Point::new(20, 50);
    send(&mut ui, Input::Wheel { at, dx: 0, dy: 40 });
    let st = frame(&mut ui, 100, 200);
    assert!(!st.laid_out, "défiler ne remet rien en page");
    assert_eq!(ui.rect(rows[0]).unwrap().y0(), -40);
    let d = ui.take_damage();
    assert!(
        ui.rect(area).unwrap().contains_rect(&d.bounds()),
        "les dégâts restent dans la vue : {:?}",
        d.bounds()
    );
    // Une ligne cachée par le rognage ne reçoit pas le pointeur.
    send(&mut ui, Input::PointerMove(Point::new(20, 110)));
    assert_eq!(ui.hovered(), None);
    send(&mut ui, Input::PointerMove(Point::new(20, 90)));
    assert_eq!(ui.hovered(), Some(rows[4]));
    // Borné à contenu − vue = 320 − 100.
    for _ in 0..20 {
        send(&mut ui, Input::Wheel { at, dx: 0, dy: 40 });
    }
    frame(&mut ui, 100, 200);
    assert_eq!(ui.rect(rows[9]).unwrap().y1(), 100);
    send(&mut ui, Input::Wheel { at, dx: 0, dy: -10 });
    frame(&mut ui, 100, 200);
    assert_eq!(
        ui.rect(rows[9]).unwrap().y1(),
        110,
        "le dépassement ne s'accumule pas"
    );
}

#[test]
fn keyboard_focus_reveals_the_widget() {
    let f = fonts();
    let (mut ui, _, rows) = scroller(&f);
    frame(&mut ui, 100, 200);
    for _ in 0..5 {
        send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    }
    assert_eq!(ui.focused(), Some(rows[4]));
    frame(&mut ui, 100, 200);
    let r = ui.rect(rows[4]).unwrap();
    assert_eq!(r.y1(), 100, "la ligne focalisée est amenée juste en vue");
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::SHIFT));
    frame(&mut ui, 100, 200);
    assert_eq!(ui.rect(rows[0]).unwrap().y0(), 0);
}

#[test]
fn disabled_widget_ignores_pointer_and_loses_focus() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    frame(&mut ui, 200, 200);
    let a = center(ui.rect(ids[0]).unwrap());
    let mut work = ui.default_work();
    click(&mut ui, a, &mut MemoryClipboard::default(), &mut work).unwrap();
    ui.drain_actions().count();
    assert_eq!(ui.focused(), Some(ids[0]));
    ui.set_disabled(ids[0], true).unwrap();
    assert_eq!(ui.focused(), None);
    assert!(!ui.state(ids[0]).unwrap().hovered);
    let mut work = ui.default_work();
    click(&mut ui, a, &mut MemoryClipboard::default(), &mut work).unwrap();
    assert_eq!(ui.drain_actions().count(), 0);
    assert_eq!(ui.hovered(), None, "un widget inactif n'est pas survolé");
    // Il cache quand même ce qu'il recouvre : la racine ne reçoit rien.
    assert_eq!(ui.captured(), None);
}

#[test]
fn removal_releases_focus_and_damages_old_pixels() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    frame(&mut ui, 200, 200);
    ui.take_damage();
    let r = ui.rect(ids[3]).unwrap();
    let mut work = ui.default_work();
    ui.set_focus(Some(ids[3]), true, &mut work).unwrap();
    ui.remove(ids[3]).unwrap();
    assert_eq!(ui.focused(), None);
    frame(&mut ui, 200, 200);
    let d = ui.take_damage();
    assert!(d.rects().iter().any(|q| q.contains_rect(&r)));
}

#[test]
fn text_change_relayouts_and_shapes_only_its_owner() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Horizontal));
    root.align = jaspe_ui::Align::Start;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut ids = vec![];
    for word in ["Ouvrir", "Fermer", "Annuler"] {
        let t = ui
            .add_text(word.as_bytes(), TextStyle::label(font::CORPS), 1)
            .unwrap();
        let id = ui
            .add(
                ui.root(),
                Style::new(Kind::Leaf(Content::Measured(t.key()))),
                Probe {
                    label: Some(t),
                    ..Probe::default()
                },
            )
            .unwrap();
        ids.push((id, t));
    }
    frame(&mut ui, 400, 40);
    ui.take_damage();
    let shaped = ui.texts().shaped();
    let (last, _) = ids[2];
    let before_last = ui.rect(last).unwrap();
    let (first, t) = ids[0];
    ui.set_text(first, t, "Ouvrir le dossier".as_bytes())
        .unwrap();
    let st = frame(&mut ui, 400, 40);
    assert!(st.laid_out);
    assert!(
        ui.texts().shaped() - shaped <= 2,
        "seul le texte changé est mis en forme : {}",
        ui.texts().shaped() - shaped
    );
    let after_last = ui.rect(last).unwrap();
    assert!(
        after_last.x0() > before_last.x0(),
        "les voisins glissent : {before_last:?} {after_last:?} {:?}",
        ui.rect(first)
    );
    // Sémantique : le nom suit le texte.
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    assert!(
        s.contains("ui-tree:   button \"Ouvrir le dossier\" enabled\n"),
        "{s}"
    );
}

#[test]
fn semantic_tree_names_roles_and_states() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    frame(&mut ui, 200, 200);
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    ui.set_disabled(ids[3], true).unwrap();
    let mut s = String::new();
    ui.write_tree(&mut s).unwrap();
    assert_eq!(
        s,
        "ui-tree: group enabled\n\
         ui-tree:   group enabled\n\
         ui-tree:     button enabled focused\n\
         ui-tree:     button enabled\n\
         ui-tree:     button enabled\n\
         ui-tree:     button disabled\n"
    );
}

/// Rend `ui` entier dans une surface neuve.
fn full_render(ui: &Ui<'_, '_>, size: Size, theme: Theme) -> Vec<u32> {
    let mut s = Surface::new(
        size.width,
        size.height,
        jaspe_raster::Color::from_argb(0xFF00_FF00),
    )
    .unwrap();
    let mut region = Region::new();
    region.add(Rect::from_origin_size(Point::ORIGIN, size));
    let pal = app_palette(Scheme::DEFAULT, theme);
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    ui.render(
        &mut s.canvas(),
        Point::ORIGIN,
        &region,
        &mut Resources {
            palette: pal,
            glyphs: &mut glyphs,
            icons: &mut icons,
        },
    );
    s.data().to_vec()
}

#[test]
fn partial_renders_equal_full_renders_under_random_events() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 4);
    let size = Size::new(220, 220);
    let pal = app_palette(Scheme::DEFAULT, Theme::Dark);
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    let mut screen = Surface::new(220, 220, jaspe_raster::Color::from_argb(0xFF00_FF00)).unwrap();
    let mut rng = Rng::from_env(0x5EED_0001);
    let rounds = if cfg!(miri) { 6 } else { 300 };
    for round in 0..rounds {
        frame(&mut ui, size.width, size.height);
        let d = ui.take_damage();
        ui.render(
            &mut screen.canvas(),
            Point::ORIGIN,
            &d,
            &mut Resources {
                palette: pal,
                glyphs: &mut glyphs,
                icons: &mut icons,
            },
        );
        assert_eq!(
            screen.data(),
            full_render(&ui, size, Theme::Dark).as_slice(),
            "graine {:#x}, tour {round}",
            rng.seed()
        );
        let id = ids[rng.below(ids.len() as u64) as usize];
        let p = ui.rect(id).map_or(Point::new(1, 1), center);
        let p = p.offset(rng.range_i32(-30, 30), rng.range_i32(-30, 30));
        let input = match rng.below(7) {
            0 => Input::PointerMove(p),
            1 => Input::PointerDown(p, Button::Primary),
            2 => Input::PointerUp(p, Button::Primary),
            3 => Input::KeyDown(Key::Tab, if rng.coin() { Mods::SHIFT } else { Mods::NONE }),
            4 => Input::PointerLeave,
            5 => {
                ui.set_disabled(id, rng.coin()).unwrap();
                continue;
            }
            _ => {
                ui.set_direction(if rng.coin() { Dir::Ltr } else { Dir::Rtl });
                continue;
            }
        };
        send(&mut ui, input);
    }
}

#[test]
fn bands_on_threads_equal_one_render() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 4);
    let size = Size::new(220, 200);
    frame(&mut ui, size.width, size.height);
    let c = center(ui.rect(ids[5]).unwrap());
    send(&mut ui, Input::PointerMove(c));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    frame(&mut ui, size.width, size.height);
    let whole = full_render(&ui, size, Theme::Light);
    let pal = app_palette(Scheme::DEFAULT, Theme::Light);
    let mut s = Surface::new(size.width, size.height, jaspe_raster::Color::from_argb(0)).unwrap();
    let mut region = Region::new();
    region.add(Rect::from_origin_size(Point::ORIGIN, size));
    let rows = 32usize;
    let width = size.width as usize;
    let mut data = s.data().to_vec();
    std::thread::scope(|scope| {
        for (k, band) in data.chunks_mut(width * rows).enumerate() {
            let ui = &ui;
            let region = &region;
            scope.spawn(move || {
                let h = (band.len() / width) as u32;
                let mut c = jaspe_raster::Canvas::new(band, width as u32, h, width).unwrap();
                let mut glyphs = GlyphCache::new(1 << 20);
                let mut icons = IconCache::new(1 << 20);
                ui.render(
                    &mut c,
                    Point::new(0, (k * rows) as i32),
                    region,
                    &mut Resources {
                        palette: pal,
                        glyphs: &mut glyphs,
                        icons: &mut icons,
                    },
                );
            });
        }
    });
    let _ = &mut s;
    assert_eq!(
        data, whole,
        "bandes sur plusieurs fils = rendu d'un seul tenant"
    );
}

#[test]
fn steady_state_does_not_allocate() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut root = Style::new(Kind::Stack(Axis::Horizontal));
    root.align = jaspe_ui::Align::Start;
    root.gap = Space::S;
    let mut ui = Ui::new(fonts, root).unwrap();
    let mut ids = vec![];
    for word in ["Ouvrir", "Fermer", "Annuler", "Supprimer"] {
        let t = ui
            .add_text(word.as_bytes(), TextStyle::label(font::CORPS), 1)
            .unwrap();
        ids.push(
            ui.add(
                ui.root(),
                Style::new(Kind::Leaf(Content::Measured(t.key()))),
                Probe {
                    label: Some(t),
                    focusable: true,
                    ..Probe::default()
                },
            )
            .unwrap(),
        );
    }
    let size = Size::new(400, 40);
    let pal = app_palette(Scheme::DEFAULT, Theme::Dark);
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    let mut screen = Surface::new(400, 40, jaspe_raster::Color::from_argb(0)).unwrap();
    let mut cycle = |ui: &mut Ui<'_, '_>| {
        for &id in &ids {
            let p = center(ui.rect(id).unwrap_or(Rect::EMPTY));
            for input in [
                Input::PointerMove(p),
                Input::PointerDown(p, Button::Primary),
                Input::PointerUp(p, Button::Primary),
                Input::KeyDown(Key::Tab, Mods::NONE),
                Input::PointerLeave,
            ] {
                send(ui, input);
                frame(ui, size.width, size.height);
                let d = ui.take_damage();
                ui.render(
                    &mut screen.canvas(),
                    Point::ORIGIN,
                    &d,
                    &mut Resources {
                        palette: pal,
                        glyphs: &mut glyphs,
                        icons: &mut icons,
                    },
                );
                ui.drain_actions().count();
            }
        }
    };
    frame(&mut ui, size.width, size.height);
    cycle(&mut ui);
    let before = ui.allocations();
    let shaped = ui.texts().shaped();
    for _ in 0..if cfg!(miri) { 1 } else { 50 } {
        cycle(&mut ui);
    }
    assert_eq!(
        ui.allocations(),
        before,
        "aucune allocation en régime établi"
    );
    assert_eq!(
        ui.texts().shaped(),
        shaped,
        "aucune mise en forme en régime établi"
    );
}

#[test]
fn exhausted_budget_resumes_on_the_next_frame() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 3);
    let mut tiny = Work::new(3);
    assert_eq!(
        ui.frame(Size::new(200, 200), &mut tiny),
        Err(UiError::Exhausted)
    );
    let st = frame(&mut ui, 200, 200);
    assert!(st.painted > 0);
    let (mut fresh, _) = grid(&f, 3);
    frame(&mut fresh, 200, 200);
    for (i, &id) in ids.iter().enumerate() {
        let _ = i;
        assert_eq!(ui.display_list(id), fresh.display_list(id));
    }
    // Un budget épuisé pendant le dessin laisse le reste de la file pour
    // le passage suivant : rien n'est perdu.
    let c = center(ui.rect(ids[0]).unwrap());
    send(&mut ui, Input::PointerMove(c));
    send(&mut ui, Input::KeyDown(Key::Tab, Mods::NONE));
    let mut short = Work::new(1);
    assert_eq!(
        ui.frame(Size::new(200, 200), &mut short),
        Err(UiError::Exhausted)
    );
    frame(&mut ui, 200, 200);
    let l = ui.display_list(ids[0]).unwrap();
    assert!(l.items().iter().any(|i| matches!(i, Item::PanRing { .. })));
    assert!(l.items().iter().any(|i| matches!(
        i,
        Item::Pan {
            color: Token::Survol,
            ..
        }
    )));
}

#[test]
fn hostile_inputs_never_panic() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 3);
    let mut rng = Rng::from_env(0x0BAD_0001);
    let mut clip = MemoryClipboard::default();
    for _ in 0..if cfg!(miri) { 30 } else { 3000 } {
        let p = Point::new(rng.hostile_i32(), rng.hostile_i32());
        let input = match rng.below(9) {
            0 => Input::PointerMove(p),
            1 => Input::PointerDown(p, Button::Primary),
            2 => Input::PointerUp(p, Button::Secondary),
            3 => Input::Wheel {
                at: p,
                dx: rng.hostile_i32(),
                dy: rng.hostile_i32(),
            },
            4 => Input::KeyDown(Key::Tab, Mods::SHIFT),
            5 => Input::Text('\u{202E}'),
            6 => Input::Blur,
            7 => {
                let id = ids[rng.below(ids.len() as u64) as usize];
                let _ = ui.remove(id);
                continue;
            }
            _ => {
                let w = rng.below(5000) as u32;
                let h = rng.below(5000) as u32;
                let mut work = ui.default_work();
                let _ = ui.frame(Size::new(w, h), &mut work);
                continue;
            }
        };
        let mut work = ui.default_work();
        let _ = ui.dispatch(input, &mut clip, &mut work);
    }
    let mut work = ui.default_work();
    let _ = press(&mut ui, Key::Tab, &mut clip, &mut work);
}

/// Widget de rognages emboîtés : `depth` rognages, chacun 2 px plus
/// étroit, un aplat à chaque profondeur en descendant ; puis retour à la
/// profondeur 8, un aplat `focus`, et retour à la surface.
struct Clips {
    depth: i32,
}

impl Widget for Clips {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        for k in 1..=self.depth {
            out.push(Item::PushClip(r.inset(2 * k)));
            out.push(Item::Rect {
                rect: r,
                color: if k % 2 == 0 {
                    Token::Accent
                } else {
                    Token::Danger
                },
            });
        }
        for _ in 8..self.depth {
            out.push(Item::PopClip);
        }
        out.push(Item::Rect {
            rect: r,
            color: Token::Focus,
        });
        for _ in 0..8 {
            out.push(Item::PopClip);
        }
    }
}

#[test]
fn clips_deeper_than_the_stack_stay_paired() {
    // Au-delà de MAX_CLIP_DEPTH rognages, rien n'est dessiné jusqu'au
    // retour à cette profondeur ; chaque PopClip répond à son PushClip :
    // l'aplat posé à la profondeur k est rogné au k-ième rectangle.
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let mut st = cell();
    st.width = Dim::Px(px(100));
    st.height = Dim::Px(px(100));
    let root = ui.root();
    let id = ui.add(root, st, Clips { depth: 11 }).unwrap();
    frame(&mut ui, 100, 100);
    let r = ui.rect(id).unwrap();
    let mut s = Surface::new(100, 100, jaspe_raster::Color::from_argb(0xFF00_0000)).unwrap();
    render_all(&ui, &mut s);
    let pal = app_palette(Scheme::DEFAULT, Theme::Light);
    let accent = pal.get(Token::Accent).argb();
    let danger = pal.get(Token::Danger).argb();
    let surface = pal.get(Token::Surface).argb();
    // Pixel de la bande entre le rectangle k et le k + 1 (rangée du
    // milieu) : couleur de l'aplat de profondeur k (le dernier posé là),
    // jusqu'à la 7e ; l'aplat `focus`, posé de retour à la profondeur 8,
    // couvre la 8e bande et l'intérieur, pas la 7e.
    let focus = pal.get(Token::Focus).argb();
    let y = r.y0() + 50;
    for k in 1..=7 {
        let x = r.x0() + 2 * k;
        let want = if k % 2 == 0 { accent } else { danger };
        assert_eq!(s.pixel(x, y), Some(want), "profondeur {k}");
    }
    assert_eq!(s.pixel(r.x0() + 16, y), Some(focus), "profondeur 8");
    assert_eq!(s.pixel(r.x0() + 30, y), Some(focus), "intérieur");
    // Rien hors du premier rectangle.
    assert_eq!(s.pixel(r.x0(), y), Some(surface));
    assert_eq!(
        ui.bounds(id).unwrap(),
        r.inset(2),
        "emprise : premier rognage"
    );
}

/// Widget qui pose son texte dans une boîte plus étroite que sa largeur
/// naturelle d'une fraction de pixel.
struct Tight {
    text: TextId,
}

impl Widget for Tight {
    fn role(&self) -> Role {
        Role::Label
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let nw = cx.texts().natural(self.text).map_or(px(0), |(w, _)| w);
        let w = px(nw.floor());
        cx.text(out, self.text, cx.rect().origin(), Some(w), 1, Token::Texte);
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        out.push(self.text);
    }
}

#[test]
fn text_a_fraction_wider_than_its_box_is_clipped_to_it() {
    // Un texte au plus 1 px plus large que sa boîte n'est pas replié
    // (arrondi du cadre) mais rogné à la boîte : rien sur le voisin.
    let f = fonts();
    let mut reached = 0;
    let samples = [
        "Valider",
        "Annuler",
        "Fichier",
        "Ouvrir",
        "Enregistrer",
        "Wy",
    ];
    // Sous Miri, la moitié des libellés.
    let n = if cfg!(miri) { 3 } else { samples.len() };
    for s in samples.into_iter().take(n) {
        let fonts = Fonts {
            regular: &f.0,
            strong: &f.1,
        };
        let mut root = Style::new(Kind::Stack(Axis::Vertical));
        root.padding = jaspe_ui::Edges::all(Space::S);
        root.align = jaspe_ui::Align::Start;
        let mut ui = Ui::new(fonts, root).unwrap();
        let t = ui
            .add_text(s.as_bytes(), TextStyle::label(font::TITRE), 1)
            .unwrap();
        let root = ui.root();
        let id = ui
            .add(
                root,
                Style::new(Kind::Leaf(Content::Measured(t.key()))),
                Tight { text: t },
            )
            .unwrap();
        frame(&mut ui, 200, 60);
        let nw = ui.texts().natural(t).unwrap().0;
        if nw == px(nw.floor()) {
            continue;
        }
        let x1 = ui.rect(id).unwrap().x0() + nw.floor();
        let pal = app_palette(Scheme::DEFAULT, Theme::Light);
        let bg = jaspe_raster::Color::from_argb(pal.get(Token::Surface).argb());
        let mut shown = Surface::new(200, 60, bg).unwrap();
        render_all(&ui, &mut shown);
        // Le même paragraphe sans rognage atteint-il la colonne x1 ?
        let mut alone = Surface::new(200, 60, bg).unwrap();
        let Some(&Item::Text { origin, width, .. }) = ui
            .display_list(id)
            .unwrap()
            .items()
            .iter()
            .find(|i| matches!(i, Item::Text { .. }))
        else {
            panic!("pas de texte");
        };
        let mut glyphs = GlyphCache::new(1 << 20);
        ui.texts()
            .cached(t, width, 1)
            .unwrap()
            .draw(
                &f.1,
                &mut glyphs,
                0,
                &mut alone.canvas(),
                origin,
                jaspe_raster::Color::from_argb(pal.get(Token::Texte).argb()),
                bg,
            )
            .unwrap();
        let col = |surf: &Surface, x: i32| (0..60).any(|y| surf.pixel(x, y) != Some(bg.argb()));
        if col(&alone, x1) {
            reached += 1;
        }
        for x in x1..200 {
            assert!(
                !col(&shown, x),
                "« {s} » : colonne {x} peinte au-delà de la boîte ({x1})"
            );
        }
    }
    assert!(
        reached > 0,
        "aucun texte n'atteignait la colonne au-delà de sa boîte"
    );
}

/// I5 : la lecture du presse-papiers est bornée par celui qui la demande,
/// avec une erreur typée pour un contenu trop long ou refusé.
#[test]
fn clipboard_reads_at_most_the_bound() {
    use jaspe_ui::{Clipboard, ClipboardError, NoClipboard};
    let mut c = MemoryClipboard::default();
    let mut out = vec![b'x'; 3];
    assert_eq!(c.read(&mut out, 8), Err(ClipboardError::Refused));
    assert!(out.is_empty());
    c.write(b"abcdefghij");
    assert_eq!(
        c.read(&mut out, 4),
        Err(ClipboardError::TooLarge { len: 10 })
    );
    assert_eq!(out, b"abcd");
    assert_eq!(c.read(&mut out, 10), Ok(()));
    assert_eq!(out, b"abcdefghij");
    assert_eq!(
        c.read(&mut out, 0),
        Err(ClipboardError::TooLarge { len: 10 })
    );
    assert!(out.is_empty());
    assert_eq!(NoClipboard.read(&mut out, 8), Err(ClipboardError::Refused));
}

/// M3 (relecture 2) : révéler un widget dans deux zones horizontales
/// défilantes emboîtées, dans les deux sens. Pour chaque cible, le widget
/// focalisé au clavier finit entièrement dans les deux zones, quel que
/// soit le sens.
#[test]
fn reveal_in_nested_horizontal_areas_in_both_directions() {
    let f = fonts();
    for dir in [Dir::Ltr, Dir::Rtl] {
        for target in [0usize, 3, 9, 15, 19, 7] {
            let fonts = Fonts {
                regular: &f.0,
                strong: &f.1,
            };
            let mut root = Style::new(Kind::Stack(Axis::Vertical));
            root.align = jaspe_ui::Align::Start;
            let mut ui = Ui::new(fonts, root).unwrap();
            ui.set_direction(dir);
            let mut outer = Style::new(Kind::Stack(Axis::Horizontal));
            outer.scroll = true;
            outer.width = Dim::Px(px(200));
            let outer = ui
                .add(ui.root(), outer, jaspe_ui::Group::default())
                .unwrap();
            // Une marge à gauche de la zone intérieure, plus large que la
            // zone extérieure : il faut défiler les deux.
            ui.add(
                outer,
                Style {
                    width: Dim::Px(px(150)),
                    ..cell()
                },
                Probe::default(),
            )
            .unwrap();
            let mut inner = Style::new(Kind::Stack(Axis::Horizontal));
            inner.scroll = true;
            inner.width = Dim::Px(px(300));
            let inner = ui.add(outer, inner, jaspe_ui::Group::default()).unwrap();
            let items: Vec<_> = (0..20)
                .map(|_| ui.add(inner, cell(), Probe::focusable()).unwrap())
                .collect();
            // Et une large marge après : la borne du défilement extérieur
            // ne rattrape pas une erreur de sens.
            ui.add(
                outer,
                Style {
                    width: Dim::Px(px(1000)),
                    ..cell()
                },
                Probe::default(),
            )
            .unwrap();
            frame(&mut ui, 400, 100);
            let mut work = ui.default_work();
            ui.set_focus(Some(items[target]), true, &mut work).unwrap();
            frame(&mut ui, 400, 100);
            // Une seconde image ne change plus rien (la révélation est
            // faite en une fois).
            frame(&mut ui, 400, 100);
            let r = ui.rect(items[target]).unwrap();
            let (o, i) = (ui.rect(outer).unwrap(), ui.rect(inner).unwrap());
            let seen = |a: jaspe_geom::Rect| a.x0() <= r.x0() && r.x1() <= a.x1();
            assert!(
                seen(o) && seen(i),
                "{dir:?}, cible {target} : {r:?} hors de {o:?} ou de {i:?}"
            );
        }
    }
}

/// M7 (relecture 2) : un widget ajouté dans la case d'un widget retiré
/// reprend la liste d'affichage de la case, capacité et compteur de
/// croissance compris : retirer puis ajouter n'alloue pas de liste, et
/// `Ui::allocations` ne perd rien.
#[test]
fn remove_then_add_reuses_the_display_list() {
    let f = fonts();
    let (mut ui, ids) = grid(&f, 2);
    frame(&mut ui, 200, 200);
    let g = ui.parent(ids[0]).unwrap();
    let list = ui.display_list(ids[3]).unwrap();
    let (cap, grew) = (list.capacity(), list.grew());
    assert!(cap > 0 && grew > 0);
    let before = ui.allocations();
    ui.remove(ids[3]).unwrap();
    let b = ui.add(g, cell(), Probe::focusable()).unwrap();
    let list = ui.display_list(b).unwrap();
    assert!(list.items().is_empty());
    assert_eq!(
        (list.capacity(), list.grew()),
        (cap, grew),
        "liste de la case reprise"
    );
    frame(&mut ui, 200, 200);
    assert!(ui.allocations() >= before, "compteur perdu");
}

/// Widget qui pose une icône de 24 px en son coin.
struct IconProbe;

impl Widget for IconProbe {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        out.push(Item::Icon {
            origin: r.origin(),
            icon: jaspe_icons::IconId::of("carre"),
            size: jaspe_icons::IconSize::S24,
            line: None,
        });
        out.push(Item::Icon {
            origin: r.origin().offset(30, 0),
            icon: jaspe_icons::IconId::of("autre"),
            size: jaspe_icons::IconSize::S24,
            line: Some(Token::Texte),
        });
    }
}

/// Dessin d'essai : un carré plein, rouge en multicolore, dans la couleur
/// du trait sinon ; rien pour une icône inconnue.
fn square_draw(
    canvas: &mut jaspe_raster::Canvas<'_>,
    icon: jaspe_icons::IconId,
    size: jaspe_icons::IconSize,
    origin: Point,
    line: Option<jaspe_raster::Color>,
    _palette: &jaspe_theme::AppPalette,
) {
    let c = match (icon == jaspe_icons::IconId::of("carre"), line) {
        (true, None) => jaspe_raster::Color::rgb(255, 0, 0),
        (false, Some(c)) => c,
        _ => return,
    };
    let s = size.px() as i32;
    canvas.fill_rect(
        Rect::from_ltrb(origin.x, origin.y, origin.x + s, origin.y + s),
        c,
    );
}

#[test]
fn pre_rendered_icons_are_drawn_by_the_hook_only() {
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let mut st = cell();
    st.width = Dim::Px(px(60));
    let w = ui.add(ui.root(), st, IconProbe).unwrap();
    frame(&mut ui, 80, 40);
    let size = Size::new(80, 40);
    let without = full_render(&ui, size, Theme::Light);
    let at = |img: &[u32], x: usize, y: usize| img[y * 80 + x];
    let r = ui.rect(w).unwrap();
    let (x, y) = (r.x0() as usize, r.y0() as usize);
    assert_ne!(
        at(&without, x + 5, y + 5),
        0xffff_0000,
        "sans dessin posé : rien"
    );
    let _ = ui.take_damage();
    frame(&mut ui, 80, 40);
    assert!(ui.take_damage().is_empty());
    ui.set_icon_draw(square_draw);
    frame(&mut ui, 80, 40);
    assert!(
        !ui.take_damage().is_empty(),
        "listes refaites, fenêtre abîmée"
    );
    frame(&mut ui, 80, 40);
    let with = full_render(&ui, size, Theme::Light);
    assert_eq!(at(&with, x + 5, y + 5), 0xffff_0000);
    assert_eq!(at(&with, x + 23, y + 23), 0xffff_0000);
    let ink = app_palette(Scheme::DEFAULT, Theme::Light)
        .get(Token::Texte)
        .argb();
    assert_eq!(
        at(&with, x + 35, y + 5),
        ink,
        "forme trait : couleur du jeton"
    );
    assert_eq!(at(&with, x + 26, y + 5), at(&without, x + 26, y + 5));
}

/// Widget qui dessine un texte du magasin à des largeurs fixes.
struct Widths {
    text: TextId,
    widths: &'static [i32],
    declares: bool,
}

impl Widget for Widths {
    fn role(&self) -> Role {
        Role::Label
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        for &w in self.widths {
            cx.text(
                out,
                self.text,
                cx.rect().origin(),
                Some(px(w)),
                0,
                Token::Texte,
            );
        }
    }

    fn texts(&self, out: &mut Vec<TextId>) {
        if self.declares {
            out.push(self.text);
        }
    }
}

/// Largeurs des éléments de texte de la liste gardée d'un widget.
fn text_widths(ui: &Ui<'_, '_>, id: WidgetId) -> Vec<Option<Fixed>> {
    let items = ui.display_list(id).unwrap().items();
    items
        .iter()
        .filter_map(|i| match i {
            Item::Text { width, .. } => Some(*width),
            _ => None,
        })
        .collect()
}

#[test]
fn a_text_belongs_to_the_first_widget_that_draws_it() {
    // Un texte n'a qu'une mise en forme dessinée : deux widgets qui le
    // dessinent à deux largeurs se la prendraient tour à tour (relecture
    // 3, N4). Le premier à le dessiner le possède ; le dessin d'un autre
    // est refusé (rien dans sa liste) et compté, quel que soit le widget
    // repeint en dernier.
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let t = ui
        .add_text(b"un texte, deux widgets", TextStyle::label(font::CORPS), 0)
        .unwrap();
    let root = ui.root();
    let add = |ui: &mut Ui<'_, '_>, widths, declares| {
        let view = Widths {
            text: t,
            widths,
            declares,
        };
        ui.add(root, cell(), view).unwrap()
    };
    let a = add(&mut ui, &[60], false);
    let b = add(&mut ui, &[90], true);
    frame(&mut ui, 200, 200);
    assert_eq!(text_widths(&ui, a), [Some(px(60))]);
    assert_eq!(text_widths(&ui, b), []);
    assert_eq!(ui.missing_texts(), 1);
    for (round, id) in [b, a, b].into_iter().enumerate() {
        ui.repaint(id).unwrap();
        frame(&mut ui, 200, 200);
        assert_eq!(text_widths(&ui, a), [Some(px(60))], "tour {round}");
        assert_eq!(text_widths(&ui, b), [], "tour {round}");
    }
    assert_eq!(ui.missing_texts(), 3, "un refus par dessin de l'autre");
    // L'autre déclare le texte sans le posséder : le retirer ne le rend
    // pas.
    ui.remove(b).unwrap();
    assert!(ui.texts().get(t).is_some());
    // Le propriétaire (qui ne le déclare pas) retiré, le texte est à qui
    // le dessinera.
    ui.remove(a).unwrap();
    assert!(ui.texts().get(t).is_some());
    let c = add(&mut ui, &[90], true);
    frame(&mut ui, 200, 200);
    assert_eq!(text_widths(&ui, c), [Some(px(90))]);
    assert_eq!(ui.missing_texts(), 3);
    ui.remove(c).unwrap();
    assert!(ui.texts().get(t).is_none(), "déclaré et possédé : rendu");
}

#[test]
fn the_last_width_painted_is_the_one_drawn() {
    // Un même widget qui dessine un texte à deux largeurs dans la même
    // liste : la dernière demandée est la seule mise en forme dessinée,
    // à la première image comme après chaque nouveau dessin (avant, elles
    // alternaient), et l'élément sans paragraphe est compté.
    let f = fonts();
    let fonts = Fonts {
        regular: &f.0,
        strong: &f.1,
    };
    let mut ui = Ui::new(fonts, Style::new(Kind::Stack(Axis::Vertical))).unwrap();
    let t = ui
        .add_text(b"un texte, deux largeurs", TextStyle::label(font::CORPS), 0)
        .unwrap();
    let root = ui.root();
    let view = Widths {
        text: t,
        widths: &[60, 90],
        declares: true,
    };
    let a = ui.add(root, cell(), view).unwrap();
    for round in 1..=4 {
        ui.repaint(a).unwrap();
        frame(&mut ui, 200, 200);
        assert_eq!(text_widths(&ui, a), [Some(px(60)), Some(px(90))]);
        let cached = |w| ui.texts().cached(t, Some(px(w)), 0).is_some();
        assert_eq!((cached(60), cached(90)), (false, true), "tour {round}");
        assert_eq!(ui.missing_texts(), round, "tour {round}");
    }
}

/// Une interface non opaque (décoration d'une fenêtre, bandeau posé sur le
/// bureau) ne peint pas de fond : ce que l'appelant a composé dessous
/// reste, seuls ses widgets sont dessinés par-dessus.
#[test]
fn a_non_opaque_interface_keeps_what_is_under_it() {
    const UNDER: u32 = 0xFF12_3456;
    let f = fonts();
    let (mut ui, ids) = grid(&f, 1);
    assert!(ui.opaque());
    frame(&mut ui, 64, 56);
    let _ = ui.take_damage();
    let mut opaque = Surface::new(64, 56, jaspe_raster::Color::from_argb(UNDER)).unwrap();
    render_all(&ui, &mut opaque);
    assert!(opaque.data().iter().all(|p| *p != UNDER));

    ui.set_opaque(false);
    assert!(!ui.opaque());
    // Le fond change sous toute l'interface : tout est à recomposer.
    assert_eq!(ui.take_damage().bounds(), Rect::from_ltrb(0, 0, 64, 56));
    let mut bare = Surface::new(64, 56, jaspe_raster::Color::from_argb(UNDER)).unwrap();
    render_all(&ui, &mut bare);
    // Le témoin est un aplat à pans de 2 px : ses coins coupés laissent
    // voir le dessous.
    let cell = jaspe_geom::PanRect::new(ui.rect(ids[0]).unwrap(), 2);
    for y in 0..56 {
        for x in 0..64 {
            let (o, b) = (opaque.pixel(x, y).unwrap(), bare.pixel(x, y).unwrap());
            if cell.contains(Point::new(x, y)) {
                assert_eq!(b, o, "le widget est dessiné pareil en ({x}, {y})");
            } else {
                assert_eq!(b, UNDER, "rien n'est peint hors du widget en ({x}, {y})");
            }
        }
    }
    // Répéter le réglage n'abîme rien.
    ui.set_opaque(false);
    assert!(ui.take_damage().is_empty());
}

/// Widget qui pose une image fixe de l'appelant sur toute sa boîte.
#[derive(Default)]
struct Picture;

impl Widget for Picture {
    fn role(&self) -> Role {
        Role::Group
    }
    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        out.push(Item::Image {
            rect: cx.rect(),
            image: jaspe_ui::display::ImageId(7),
        });
    }
}

/// Source d'images qui garde un état : ce qu'un crochet sans contexte
/// ([`Ui::set_image_draw`]) ne peut pas faire. Le compositeur y range les
/// aperçus de ses fenêtres.
struct Tints {
    asked: Vec<(u64, Rect)>,
}

impl jaspe_ui::Images for Tints {
    fn draw(
        &mut self,
        canvas: &mut jaspe_raster::Canvas<'_>,
        image: jaspe_ui::display::ImageId,
        rect: Rect,
    ) {
        self.asked.push((image.0, rect));
        canvas.fill_rect(
            rect,
            jaspe_raster::Color::from_argb(0xFF00_0000 | image.0 as u32),
        );
    }
}

#[test]
fn a_render_can_draw_images_from_a_stateful_source() {
    let f = fonts();
    let (mut ui, _) = grid(&f, 1);
    let pic = ui.add(ui.root(), cell(), Picture).unwrap();
    frame(&mut ui, 64, 56);
    let at = ui.rect(pic).unwrap();
    assert_eq!(at.size(), Size::new(40, 32));
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, 64, 56));
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 16);
    let mut res = Resources {
        palette: app_palette(Scheme::DEFAULT, Theme::Light),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    // Sans source, l'image n'est pas dessinée (le fond reste).
    let mut plain = Surface::new(64, 56, jaspe_raster::Color::from_argb(0)).unwrap();
    assert_eq!(
        ui.render(&mut plain.canvas(), Point::ORIGIN, &region, &mut res),
        0
    );
    let mut s = Surface::new(64, 56, jaspe_raster::Color::from_argb(0)).unwrap();
    let mut tints = Tints { asked: Vec::new() };
    assert_eq!(
        ui.render_with(
            &mut s.canvas(),
            Point::ORIGIN,
            &region,
            &mut res,
            &mut tints
        ),
        0
    );
    assert_eq!(tints.asked, [(7, at)]);
    for y in 0..56 {
        for x in 0..64 {
            let want = if at.contains(Point::new(x, y)) {
                0xFF00_0007
            } else {
                plain.pixel(x, y).unwrap()
            };
            assert_eq!(s.pixel(x, y), Some(want), "({x}, {y})");
        }
    }
    // Le canevas décalé : la zone donnée à la source suit.
    let mut shifted = Surface::new(40, 40, jaspe_raster::Color::from_argb(0)).unwrap();
    let mut tints = Tints { asked: Vec::new() };
    ui.render_with(
        &mut shifted.canvas(),
        Point::new(5, 3),
        &region,
        &mut res,
        &mut tints,
    );
    assert_eq!(tints.asked, [(7, at.translate(-5, -3))]);
}
