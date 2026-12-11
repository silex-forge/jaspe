//! Propriété : après toute suite de mutations (textes, styles, largeur de
//! la fenêtre, ajouts et retraits, sens, cases, budgets épuisés), l'écran
//! tenu à jour par les seuls dégâts est identique, au pixel, au rendu
//! entier d'une interface **neuve** construite dans le même état. Un rendu
//! comparé à la même interface ne verrait pas une erreur d'état partagé
//! (mise en forme perdue, cache périmé).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, Renderer};
use jaspe_geom::{Fixed, Size};
use jaspe_testkit::Rng;
use jaspe_text::Work;
use jaspe_theme::{Theme, Token, font};
use jaspe_ui::{
    Axis, Content, Dim, Dir, Group, Kind, Reply, Space, Style, TextId, Ui, UiError, WidgetId,
};
use jaspe_widgets::{Button, ButtonKind, CheckBox, Label, TextField};

/// Textes : longs (repliés), courts, marques empilées au-dessus et
/// au-dessous, approches négatives, droite-à-gauche, vide.
const TEXTS: [&str; 10] = [
    "Un libellé assez long pour passer à la ligne dans une colonne étroite",
    "court",
    "i",
    "Za\u{302}\u{302}\u{302}\u{302}\u{302}\u{302}",
    "q\u{323}\u{323}\u{323}\u{323}y fjord",
    "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} et la suite en français",
    "Rapport annuel 2026 — version définitive",
    "",
    "il!",
    "Ţ\u{308}\u{308}\u{301} et É",
];

/// Valeurs de champ (assez courtes pour tenir : le défilement du champ
/// dépend de son curseur).
const VALUES: [&str; 4] = ["Factures", "", "\u{5e9}\u{5dc}", "a\u{302}\u{302}\u{302}"];

#[derive(Clone, Copy, Debug)]
enum Spec {
    Label { text: usize, title: bool, style: u8 },
    Button { text: usize, primary: bool },
    Check { text: usize, on: bool },
    Field { value: usize },
}

#[derive(Clone, Debug)]
struct Model {
    rows: Vec<Vec<Spec>>,
    width: u32,
    rtl: bool,
}

const HEIGHT: u32 = 360;

fn label_style(t: TextId, variant: u8) -> Style {
    let mut st = Style::new(Kind::Leaf(Content::Measured(t.key())));
    match variant {
        // Sans effet visible : la feuille est seulement remesurée.
        1 => st.max_height = Fixed::from_int(10_000),
        2 => st.width = Dim::Px(Fixed::from_int(140)),
        _ => {}
    }
    st
}

fn row_style() -> Style {
    let mut st = Style::new(Kind::Stack(Axis::Horizontal));
    st.gap = Space::S;
    st.align = jaspe_ui::Align::Start;
    st
}

/// Widget vivant : identifiant, texte modifiable.
type Live = (WidgetId, Option<TextId>);

fn add_spec(ui: &mut Ui<'_, 'static>, row: WidgetId, spec: Spec) -> Live {
    match spec {
        Spec::Label { text, title, style } => {
            let kind = if title { font::TITRE } else { font::CORPS };
            let id = Label::add(ui, row, TEXTS[text], kind, Token::Texte).unwrap();
            let t = ui.get::<Label>(id).unwrap().text();
            if style != 0 {
                ui.set_style(id, label_style(t, style)).unwrap();
            }
            (id, Some(t))
        }
        Spec::Button { text, primary } => {
            let kind = if primary {
                ButtonKind::Primary
            } else {
                ButtonKind::Normal
            };
            let id = Button::add(ui, row, TEXTS[text], kind, false).unwrap();
            let t = ui.get::<Button>(id).unwrap().label();
            (id, Some(t))
        }
        Spec::Check { text, on } => (CheckBox::add(ui, row, TEXTS[text], on).unwrap(), None),
        Spec::Field { value } => {
            let id = TextField::add(ui, row, "Nom", "Indice", VALUES[value]).unwrap();
            let t = ui.get::<TextField>(id).unwrap().text();
            (id, Some(t))
        }
    }
}

fn build<'e>(env: &'e Env, m: &Model) -> (Ui<'e, 'static>, Vec<(WidgetId, Vec<Live>)>) {
    let mut ui = env.ui(Axis::Vertical);
    let root = ui.root();
    let mut rows = Vec::new();
    for specs in &m.rows {
        let row = ui.add(root, row_style(), Group::default()).unwrap();
        let live = specs.iter().map(|&s| add_spec(&mut ui, row, s)).collect();
        rows.push((row, live));
    }
    if m.rtl {
        ui.set_direction(Dir::Rtl);
    }
    (ui, rows)
}

fn random_spec(rng: &mut Rng) -> Spec {
    let text = rng.below(TEXTS.len() as u64) as usize;
    match rng.below(4) {
        0 => Spec::Label {
            text,
            title: rng.coin(),
            style: rng.below(3) as u8,
        },
        1 => Spec::Button {
            text,
            primary: rng.coin(),
        },
        2 => Spec::Check {
            text,
            on: rng.coin(),
        },
        _ => Spec::Field {
            value: rng.below(VALUES.len() as u64) as usize,
        },
    }
}

/// Passage d'image, parfois à budgets épuisés (rendus intermédiaires des
/// dégâts compris), jusqu'au succès.
fn frame_with(ui: &mut Ui<'_, '_>, rd: &mut Renderer, size: Size, rng: &mut Rng) {
    if rng.below(3) == 0 {
        // Budgets croissants, de quelques pas à plus qu'il n'en faut :
        // l'épuisement tombe dans la mise en page, le placement ou le
        // dessin selon le tirage.
        let mut budget = rng.below(64) + 1;
        loop {
            let mut work = Work::new(budget);
            budget = budget.saturating_mul(rng.below(3) + 2) / 2 + rng.below(32);
            match ui.frame(size, &mut work) {
                Ok(_) => return rd.draw(ui),
                Err(UiError::Exhausted) => {
                    if rng.coin() {
                        // Entre deux passages épuisés, l'écran dessiné par
                        // les dégâts est le rendu entier des listes gardées.
                        rd.draw(ui);
                        let mut full = Renderer::new_like(rd);
                        full.draw_all(ui);
                        assert_eq!(rd.diff_in(&full, size), 0, "passage épuisé");
                    }
                }
                Err(e) => panic!("{e}"),
            }
            if budget > ui.default_work().limit() {
                break;
            }
        }
    }
    let mut work = ui.default_work();
    ui.frame(size, &mut work).unwrap();
    rd.draw(ui);
}

fn run(seed: u64, steps: usize, env: &Env) {
    let mut rng = Rng::new(seed);
    let mut model = Model {
        rows: (0..3)
            .map(|_| (0..3).map(|_| random_spec(&mut rng)).collect())
            .collect(),
        width: 320,
        rtl: false,
    };
    let (mut ui, mut rows) = build(env, &model);
    let size = |m: &Model| Size::new(m.width, HEIGHT);
    let mut rd = env.renderer(420, HEIGHT, Theme::Light);
    let mut steps_done = 0;
    while steps_done < steps {
        steps_done += 1;
        let r = rng.below(model.rows.len() as u64) as usize;
        let n = model.rows[r].len();
        let k = if n == 0 {
            0
        } else {
            rng.below(n as u64) as usize
        };
        match rng.below(8) {
            0 | 1 if n > 0 => {
                // Texte d'une étiquette, d'un bouton ou d'un champ.
                let (id, t) = rows[r].1[k];
                let Some(t) = t else { continue };
                match &mut model.rows[r][k] {
                    Spec::Label { text, .. } | Spec::Button { text, .. } => {
                        *text = rng.below(TEXTS.len() as u64) as usize;
                        ui.set_text(id, t, TEXTS[*text].as_bytes()).unwrap();
                    }
                    Spec::Field { value } => {
                        *value = rng.below(VALUES.len() as u64) as usize;
                        ui.set_text(id, t, VALUES[*value].as_bytes()).unwrap();
                    }
                    Spec::Check { .. } => {}
                }
            }
            2 if n > 0 => {
                // Style d'une étiquette (parfois sans effet visible).
                let (id, t) = rows[r].1[k];
                if let (Spec::Label { style, .. }, Some(t)) = (&mut model.rows[r][k], t) {
                    *style = rng.below(3) as u8;
                    ui.set_style(id, label_style(t, *style)).unwrap();
                }
            }
            3 => model.width = rng.range_i32(200, 420) as u32,
            4 if n < 5 => {
                let spec = random_spec(&mut rng);
                model.rows[r].push(spec);
                let live = add_spec(&mut ui, rows[r].0, spec);
                rows[r].1.push(live);
            }
            5 if n > 0 => {
                model.rows[r].remove(k);
                let (id, _) = rows[r].1.remove(k);
                ui.remove(id).unwrap();
            }
            6 => {
                model.rtl = !model.rtl;
                ui.set_direction(if model.rtl { Dir::Rtl } else { Dir::Ltr });
            }
            7 if n > 0 => {
                let (id, _) = rows[r].1[k];
                if let Spec::Check { on, .. } = &mut model.rows[r][k] {
                    *on = !*on;
                    let v = *on;
                    ui.update::<CheckBox, _>(id, |c, _| {
                        c.set_checked(v);
                        (Reply::REPAINT, ())
                    })
                    .unwrap();
                }
            }
            _ => continue,
        }
        frame_with(&mut ui, &mut rd, size(&model), &mut rng);
        let (mut fresh, _) = build(env, &model);
        let mut work = fresh.default_work();
        fresh.frame(size(&model), &mut work).unwrap();
        let mut whole = env.renderer(420, HEIGHT, Theme::Light);
        whole.draw_all(&fresh);
        // Hors de la fenêtre courante, l'écran suivi garde d'anciens
        // pixels : on ne compare que la fenêtre.
        let diff = rd.diff_in(&whole, size(&model));
        assert_eq!(
            diff, 0,
            "graine {seed}, pas {steps_done} : {diff} pixels différents d'une interface neuve \
             ({model:?})"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "rendus entiers à chaque pas : sur l'hôte ; sous Miri, les mêmes chemins par review2 et les tests de jaspe-ui"
)]
fn incremental_render_equals_a_fresh_ui() {
    let env = Env::new();
    // INCR_SEEDS=n : plus de graines (recherche de contre-exemples).
    let more = std::env::var("INCR_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok());
    let (seeds, steps) = (more.unwrap_or(24), 40);
    // INCR_ONLY=graine : cette graine seule (mise au point).
    if let Some(seed) = std::env::var("INCR_ONLY").ok().and_then(|s| s.parse().ok()) {
        return run(seed, steps, &env);
    }
    for seed in 0..seeds {
        run(0x1ac5_0000 + seed, steps, &env);
    }
}

/// Contre-exemples trouvés par la propriété (sur 1 500 graines), gardés :
/// - 0x1ac5_0008 : le sens de l'interface change, la liste d'un indice de
///   champ reste la même alors que son paragraphe change (le sens fait
///   désormais partie de l'élément de texte) ;
/// - 0x1ac5_0095 : la fenêtre s'élargit, un passage épuisé relit la
///   géométrie sans refaire les listes et l'écran est dessiné entre-temps
///   (une liste gardée se dessine désormais dans le rognage avec lequel
///   elle a été gardée).
#[test]
#[cfg_attr(miri, ignore = "graines entières : couvertes sur l'hôte")]
fn incremental_counterexamples_stay_fixed() {
    let env = Env::new();
    for seed in [0x1ac5_0008, 0x1ac5_0095] {
        run(seed, 40, &env);
    }
}
