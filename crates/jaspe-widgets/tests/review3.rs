//! Relecture 3 : chaque preuve reprise comme test (rouge avant la
//! correction, vert après). Le rendu est comparé à celui d'une interface
//! neuve construite dans le même état.
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, frame, send};
use jaspe_geom::{Fixed, Point, Rect, Region, Size, Work};
use jaspe_icons::IconCache;
use jaspe_raster::{Color, Surface};
use jaspe_text::GlyphCache;
use jaspe_theme::{Scheme, Theme, Token, app_palette, font};
use jaspe_ui::{
    Axis, Content, DisplayList, Group, Input, Item, Justify, Key, Kind, MAX_TEXT_BYTES, Mods,
    PaintCx, Resources, Role, Space, Style, TextId, TextStyle, Ui, UiError, Widget, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, Label, TextField};

const LONG: &str =
    "Un libellé assez long pour passer à la ligne dans une colonne étroite de la fenêtre";

/// Rendu entier sur un écran neuf ; rend aussi les textes absents du rendu.
fn whole(ui: &Ui<'_, '_>, w: u32, h: u32) -> (Surface, u32) {
    let mut screen = Surface::new(w, h, Color::from_argb(0xFF00_FF00)).unwrap();
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 20);
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, w as i32, h as i32));
    let mut res = Resources {
        palette: app_palette(Scheme::DEFAULT, Theme::Light),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    let missing = ui.render(&mut screen.canvas(), Point::ORIGIN, &region, &mut res);
    (screen, missing)
}

/// Pixels qui diffèrent entre deux écrans de même taille.
fn diff(a: &Surface, b: &Surface) -> usize {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x != y)
        .count()
}

/// Une petite fenêtre ordinaire : deux étiquettes repliées et une rangée
/// de boutons.
fn window(env: &Env) -> (Ui<'_, 'static>, Vec<WidgetId>) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let mut ids = Vec::new();
    ids.push(Label::add(&mut ui, root, LONG, font::CORPS, Token::Texte).unwrap());
    let mut row = Style::new(Kind::Stack(Axis::Horizontal));
    row.gap = Space::S;
    row.justify = Justify::End;
    let r = ui.add(root, row, Group::default()).unwrap();
    ids.push(r);
    for name in ["Annuler", "Enregistrer", "Fermer"] {
        ids.push(Button::add(&mut ui, r, name, ButtonKind::Normal, false).unwrap());
    }
    ids.push(Label::add(&mut ui, root, LONG, font::CORPS, Token::TexteDoux).unwrap());
    (ui, ids)
}

/// N1 : une image à court de budget à une autre taille de fenêtre, puis
/// retour à la taille d'avant. À **tous** les budgets qui s'épuisent, les
/// rectangles et les pixels sont ceux d'une interface neuve (avant la
/// correction : 21 budgets sur 1 255 laissaient jusqu'à 16 063 pixels
/// faux, l'étiquette gardant le rectangle de l'autre taille).
#[test]
#[cfg_attr(
    miri,
    ignore = "1 255 fenêtres mises en page et dessinées : trop lent sous Miri ; sous Miri, exhausted_at_another_size_then_back_leaves_no_stale_frame et incremental_equals_full_under_random_mutations (jaspe-layout), où est la correction"
)]
fn n1_exhausted_frame_at_another_size_then_back_equals_a_fresh_ui() {
    const A: (u32, u32) = (360, 220);
    const B: (u32, u32) = (250, 300);
    let env = Env::new();
    let (mut fresh, fresh_ids) = window(&env);
    frame(&mut fresh, A.0, A.1);
    let (want, _) = whole(&fresh, A.0, A.1);
    let want_rects: Vec<_> = fresh_ids.iter().map(|&i| fresh.rect(i)).collect();
    let mut exhausted = 0u32;
    for budget in 1..200_000u64 {
        let (mut ui, ids) = window(&env);
        frame(&mut ui, A.0, A.1);
        let mut small = Work::new(budget);
        match ui.frame(Size::new(B.0, B.1), &mut small) {
            Err(UiError::Exhausted) => exhausted += 1,
            Ok(_) => break,
            Err(e) => panic!("{e:?}"),
        }
        // Retour à la taille d'avant, budget entier.
        frame(&mut ui, A.0, A.1);
        let rects: Vec<_> = ids.iter().map(|&i| ui.rect(i)).collect();
        assert_eq!(rects, want_rects, "budget {budget} : rectangles");
        let (got, missing) = whole(&ui, A.0, A.1);
        assert_eq!(missing, 0, "budget {budget}");
        assert_eq!(diff(&got, &want), 0, "budget {budget} : pixels");
    }
    assert!(exhausted >= 3, "{exhausted} budgets épuisés seulement");
}

/// `unit` répété jusqu'à `bytes` octets au plus.
fn repeated(unit: &str, bytes: usize) -> String {
    unit.chars()
        .cycle()
        .take(bytes / unit.len() * unit.chars().count())
        .collect()
}

const FRENCH: &str = "Le vif renard brun saute. ";

/// N2 : le budget par défaut compte le texte (256 pas par octet, comme sa
/// documentation le dit). Une étiquette de 64 Kio, la borne d'un texte,
/// s'affiche à la première image, avec de la marge, dans trois écritures.
/// Avant la correction : jamais au-delà de 2 Kio environ.
#[test]
#[cfg_attr(
    miri,
    ignore = "textes de 64 Kio mis en forme : trop lent sous Miri ; sous Miri, n2_a_short_budget_truncates_long_texts_and_draws_the_rest, qui passe par le même budget"
)]
fn n2_default_work_covers_every_bounded_text() {
    let env = Env::new();
    let mut worst = 0.0f64;
    for unit in [FRENCH, "a\u{0301}\u{0302}", "שלום עולם, مرحبا بالعالم. "] {
        for bytes in [256usize, 4096, 16_384, MAX_TEXT_BYTES] {
            let text = repeated(unit, bytes);
            let mut ui = env.ui(Axis::Vertical);
            let root = ui.root();
            let label = Label::add(&mut ui, root, &text, font::CORPS, Token::Texte).unwrap();
            let mut work = ui.default_work();
            let limit = work.limit();
            ui.frame(Size::new(640, 480), &mut work)
                .unwrap_or_else(|e| panic!("{} octets de {unit:?} : {e:?}", text.len()));
            worst = worst.max(work.spent() as f64 / limit as f64);
            assert!(
                work.spent().saturating_mul(2) <= limit,
                "{} octets de {unit:?} : {} pas sur {limit}, marge trop mince",
                text.len(),
                work.spent()
            );
            assert_eq!(ui.truncated_texts(), 0);
            assert!(
                ui.display_list(label)
                    .unwrap()
                    .items()
                    .iter()
                    .any(|i| matches!(i, Item::Text { .. }))
            );
            assert_eq!(whole(&ui, 640, 480).1, 0, "texte absent du rendu");
        }
    }
    println!("N2 : au pire {:.0} % du budget par défaut", worst * 100.0);
}

/// N2 : un budget trop court pour le texte ne laisse jamais la fenêtre
/// vide indéfiniment. Chaque image épuisée divise par quatre la longueur
/// des textes mis en forme ; en dix images au plus l'image se fait, le
/// long texte tronqué et signalé, le reste de l'interface en entier. La
/// suite est déterministe, et un budget suffisant rend tout le texte.
#[test]
fn n2_a_short_budget_truncates_long_texts_and_draws_the_rest() {
    let env = Env::new();
    // Sous Miri, un texte, un budget et une fenêtre plus petits : la même
    // échelle descendue jusqu'au bout. Chaque image épuisée y coûte en
    // proportion du budget (13 s pour 1 200) : 900 tient encore le bouton.
    let (bytes, budget, w, h) = if cfg!(miri) {
        (80, 900, 160, 100)
    } else {
        (MAX_TEXT_BYTES, 100_000, 360, 220)
    };
    let build = || {
        let mut ui = env.ui(Axis::Vertical);
        let root = ui.root();
        let text = repeated(FRENCH, bytes);
        let long = Label::add(&mut ui, root, &text, font::CORPS, Token::Texte).unwrap();
        let button = Button::add(&mut ui, root, "Fermer", ButtonKind::Normal, false).unwrap();
        (ui, long, button)
    };
    // Images au même budget court jusqu'à la première réussie ; rend la
    // borne des textes après chacune.
    let starve = |ui: &mut Ui<'_, '_>| {
        let mut caps = Vec::new();
        for _ in 0..10 {
            let mut work = Work::new(budget);
            let r = ui.frame(Size::new(w, h), &mut work);
            caps.push(ui.texts().cap());
            match r {
                Ok(_) => return caps,
                Err(UiError::Exhausted) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        panic!("dix images épuisées de suite : la fenêtre reste vide ({caps:?})");
    };
    let (mut ui, long, button) = build();
    let caps = starve(&mut ui);
    println!("N2 : bornes des textes après chaque image : {caps:?}");
    assert!(caps.len() >= 2, "le budget devait manquer : {caps:?}");
    for (k, &cap) in caps.iter().enumerate() {
        assert_eq!(
            cap,
            MAX_TEXT_BYTES >> (2 * k),
            "échelle des bornes : {caps:?}"
        );
    }
    let cap = *caps.last().unwrap();
    assert!(cap > 0 && cap < bytes, "{caps:?}");
    // Signalé, et le texte lui-même n'est pas touché.
    assert_eq!(ui.truncated_texts(), 1);
    let drawn = |ui: &Ui<'_, '_>, id| {
        ui.display_list(id)
            .unwrap()
            .items()
            .iter()
            .filter(|i| matches!(i, Item::Text { .. }))
            .count()
    };
    assert_eq!(drawn(&ui, long), 1, "le long texte est dessiné, tronqué");
    assert_eq!(drawn(&ui, button), 1, "le reste de l'interface est dessiné");
    // Sous Miri, l'échelle et la troncature suffisent : la suite (deux
    // autres interfaces mises en forme, des écrans rastérisés) y coûte des
    // minutes et ne passe par aucun autre code.
    if cfg!(miri) {
        return;
    }
    // Déterministe : une autre interface, la même suite de budgets.
    let (mut twin, twin_long, _) = build();
    assert_eq!(starve(&mut twin), caps);
    assert_eq!(
        ui.display_list(long).unwrap().items(),
        twin.display_list(twin_long).unwrap().items()
    );
    let (got, missing) = whole(&ui, w, h);
    assert_eq!(missing, 0);
    assert_eq!(diff(&whole(&twin, w, h).0, &got), 0, "même image tronquée");
    // Une image de plus au même budget : rien à refaire, rien ne bouge.
    let mut work = Work::new(budget);
    let stats = ui.frame(Size::new(w, h), &mut work).unwrap();
    assert_eq!((stats.painted, ui.texts().cap()), (0, cap));
    // Budget suffisant : tout le texte revient, comme sur une interface
    // neuve.
    frame(&mut ui, w, h);
    assert_eq!(
        (ui.truncated_texts(), ui.texts().cap()),
        (0, MAX_TEXT_BYTES)
    );
    let (mut fresh, fresh_long, _) = build();
    frame(&mut fresh, w, h);
    // Mêmes éléments, à la révision du texte près (la dégradation et son
    // retour l'ont fait avancer).
    let items = |ui: &Ui<'_, '_>, id| {
        let mut items = ui.display_list(id).unwrap().items().to_vec();
        for item in &mut items {
            if let Item::Text { rev, .. } = item {
                *rev = 0;
            }
        }
        items
    };
    assert_eq!(items(&ui, long), items(&fresh, fresh_long));
    assert_eq!(diff(&whole(&ui, w, h).0, &whole(&fresh, w, h).0), 0);
}

/// N2 : un champ de saisie dont le texte est tronqué par la dégradation
/// reste utilisable sans panique (curseur, sélection, saisie, effacement),
/// et retrouve tout son texte quand le budget revient.
#[test]
#[cfg_attr(
    miri,
    ignore = "vingt images d'un champ de 400 octets : trop lent sous Miri ; sous Miri, n2_a_short_budget_truncates_long_texts_and_draws_the_rest pour l'échelle et la troncature"
)]
fn n2_a_field_survives_its_truncated_text() {
    let env = Env::new();
    let (w, h) = (360, 120);
    let value = repeated("déjà vu, ", 400);
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let field = TextField::add(&mut ui, root, "Nom", "", &value).unwrap();
    let mut work = ui.default_work();
    ui.set_focus(Some(field), true, &mut work).unwrap();
    // Budget d'un octet de texte à peine : l'échelle descend jusqu'au bout.
    let mut made = false;
    for _ in 0..12 {
        let mut small = Work::new(1_500);
        if ui.frame(Size::new(w, h), &mut small).is_ok() {
            made = true;
            break;
        }
    }
    assert!(made, "la fenêtre du champ reste vide");
    assert!(ui.texts().cap() < value.len());
    assert_eq!(ui.truncated_texts(), 1);
    let keys = [
        (Key::End, Mods::NONE),
        (Key::Left, Mods::SHIFT),
        (Key::Left, Mods::NONE),
        (Key::Home, Mods::SHIFT),
        (Key::Right, Mods::NONE),
        (Key::Backspace, Mods::NONE),
        (Key::End, Mods::NONE),
        (Key::Delete, Mods::NONE),
    ];
    for (key, mods) in keys {
        send(&mut ui, Input::KeyDown(key, mods));
        send(&mut ui, Input::Text('é'));
        let mut small = Work::new(1_500);
        let _ = ui.frame(Size::new(w, h), &mut small);
    }
    frame(&mut ui, w, h);
    assert_eq!(ui.truncated_texts(), 0);
    assert_eq!(ui.missing_texts(), 0);
    assert_eq!(whole(&ui, w, h).1, 0);
}

/// Widget d'application : dessine un texte du magasin à des largeurs
/// fixes, l'une sous l'autre.
struct Shared {
    text: TextId,
    widths: &'static [i32],
    declares: bool,
}

impl Widget for Shared {
    fn role(&self) -> Role {
        Role::Label
    }
    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let mut at = cx.rect().origin();
        for &w in self.widths {
            let width = Some(Fixed::from_int(w));
            if let Some((_, h)) = cx.text(out, self.text, at, width, 0, Token::Texte) {
                at = at.offset(0, h);
            }
        }
    }
    fn texts(&self, out: &mut Vec<TextId>) {
        if self.declares {
            out.push(self.text);
        }
    }
}

/// Deux widgets (`first`, `second`) autour d'un même texte du magasin.
fn two_views<'e>(
    env: &'e Env,
    first: &'static [i32],
    second: &'static [i32],
    declares: bool,
) -> (Ui<'e, 'static>, [WidgetId; 2], TextId) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let t = ui
        .add_text(LONG.as_bytes(), TextStyle::label(font::CORPS), 0)
        .unwrap();
    let leaf = |w: i32, h: i32| {
        Style::new(Kind::Leaf(Content::Fixed {
            width: Fixed::from_int(w),
            height: Fixed::from_int(h),
        }))
    };
    let mut add = |widths, w, h| {
        let view = Shared {
            text: t,
            widths,
            declares,
        };
        ui.add(root, leaf(w, h), view).unwrap()
    };
    let ids = [add(first, 120, 130), add(second, 260, 60)];
    (ui, ids, t)
}

/// Éléments de texte de la liste gardée d'un widget.
fn text_items(ui: &Ui<'_, '_>, id: WidgetId) -> usize {
    let items = ui.display_list(id).unwrap().items();
    items
        .iter()
        .filter(|i| matches!(i, Item::Text { .. }))
        .count()
}

/// N4 : un texte du magasin appartient à un seul widget — le premier qui
/// le déclare (`Widget::texts`), sinon le premier qui le dessine. Un autre
/// widget qui le dessine est refusé et compté par `missing_texts` ; qui
/// est refusé ne dépend pas de l'histoire : l'écran tenu à jour est celui
/// d'une interface neuve, quel que soit le widget repeint en dernier.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend six écrans de texte replié : sur l'hôte ; sous Miri, la cause par a_text_belongs_to_the_first_widget_that_draws_it (jaspe-ui)"
)]
fn n4_a_text_drawn_by_two_widgets_belongs_to_the_first() {
    let env = Env::new();
    let (w, h) = (300, 230);
    for declares in [true, false] {
        let build = || two_views(&env, &[120], &[260], declares);
        let (mut fresh, [fa, fb], _) = build();
        frame(&mut fresh, w, h);
        assert_eq!((text_items(&fresh, fa), text_items(&fresh, fb)), (1, 0));
        assert_eq!(fresh.missing_texts(), 1, "le refus est compté");
        let (want, missing) = whole(&fresh, w, h);
        assert_eq!(missing, 0, "aucune liste gardée ne cite un texte absent");
        for last in 0..2 {
            let (mut ui, ids, _) = build();
            frame(&mut ui, w, h);
            // Le second repeint seul, puis `last` : le propriétaire reste
            // le premier.
            for k in [1, last] {
                ui.repaint(ids[k]).unwrap();
                frame(&mut ui, w, h);
            }
            assert_eq!((text_items(&ui, ids[0]), text_items(&ui, ids[1])), (1, 0));
            assert!(ui.missing_texts() > 1, "chaque refus est compté");
            let (got, missing) = whole(&ui, w, h);
            assert_eq!(missing, 0);
            assert_eq!(diff(&got, &want), 0, "repeint en dernier : {last}");
        }
    }
    // Retirer le widget refusé ne retire pas le texte de son propriétaire.
    let (mut ui, [a, b], t) = two_views(&env, &[120], &[260], true);
    frame(&mut ui, w, h);
    ui.remove(b).unwrap();
    ui.repaint(a).unwrap();
    frame(&mut ui, w, h);
    assert!(ui.texts().get(t).is_some());
    assert_eq!(text_items(&ui, a), 1);
    assert_eq!(whole(&ui, w, h).1, 0);
}

/// N4, dans un seul widget : un texte a une seule mise en forme dessinée.
/// Dessiné à deux largeurs par le même widget, la dernière l'emporte,
/// toujours, et l'autre est comptée par `missing_texts` : l'écran tenu à
/// jour reste celui d'une interface neuve.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de texte replié : sur l'hôte ; sous Miri, la cause par the_last_width_painted_is_the_one_drawn (jaspe-ui)"
)]
fn n4_one_widget_two_widths_keeps_the_last_whatever_the_history() {
    let env = Env::new();
    let (w, h) = (300, 230);
    let build = || two_views(&env, &[120, 260], &[], true);
    let (mut fresh, ..) = build();
    frame(&mut fresh, w, h);
    assert_eq!(fresh.missing_texts(), 1, "la première largeur est comptée");
    let (want, missing) = whole(&fresh, w, h);
    assert_eq!(missing, 1);
    let (mut ui, [a, _], _) = build();
    frame(&mut ui, w, h);
    for round in 0..3 {
        ui.repaint(a).unwrap();
        frame(&mut ui, w, h);
        let (got, missing) = whole(&ui, w, h);
        assert_eq!((missing, diff(&got, &want)), (1, 0), "tour {round}");
    }
}
