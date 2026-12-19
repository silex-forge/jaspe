//! Propriété : après toute suite de mutations (textes, styles, largeur de
//! la fenêtre, ajouts et retraits, sens, cases, budgets épuisés), l'écran
//! tenu à jour par les seuls dégâts est identique, au pixel, au rendu
//! entier d'une interface **neuve** construite dans le même état. Un rendu
//! comparé à la même interface ne verrait pas une erreur d'état partagé
//! (mise en forme perdue, cache périmé). Les menus (couches flottantes,
//! sous-menus, élément courant au clavier) font partie de l'état, comme
//! le décalage des zones de défilement (enfants et contenu virtuel).
// Polices du moteur : ces tests demandent la source `engine` (défaut).
#![cfg(feature = "engine")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{Env, Renderer};
use jaspe_geom::{Fixed, Point, Size};
use jaspe_testkit::Rng;
use jaspe_text::Work;
use jaspe_theme::{Theme, Token, font};
use jaspe_ui::{
    Anchor, Axis, Content, Dim, Dir, DisplayList, Group, Input, Item, Key, Kind, MemoryClipboard,
    Mods, PaintCx, Placement, Reply, Space, Style, TextId, Ui, UiError, WidgetId,
};
use jaspe_widgets::{
    Button, ButtonKind, CheckBox, ItemKind, Label, Menu, MenuItem, ScrollArea, Separator,
    TextField, Toolbar, VirtualContent,
};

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
    Label {
        text: usize,
        title: bool,
        style: u8,
    },
    Button {
        text: usize,
        primary: bool,
    },
    Check {
        text: usize,
        on: bool,
    },
    Field {
        value: usize,
    },
    /// Barre d'outils : trois outils, séparateur, place, bouton, bouton de
    /// débordement (montré si la barre est trop étroite) ; `off` dit quels
    /// outils sont inactifs (un bit chacun).
    Tools {
        off: u8,
    },
    /// Zone de défilement de 120 × 72 px : `lines` étiquettes (ou lignes
    /// virtuelles de 20 px si `virt`), décalage relu après chaque pas.
    Scroll {
        lines: usize,
        virt: bool,
        offset: i64,
    },
}

/// Contenu virtuel : bandes de 20 px alternées.
struct Bands(i64);

impl VirtualContent for Bands {
    fn height(&self) -> i64 {
        self.0 * 20
    }

    fn paint(
        &mut self,
        _cx: &mut PaintCx<'_, '_, '_>,
        out: &mut DisplayList,
        view: jaspe_geom::Rect,
        offset: i64,
    ) {
        let mut line = offset / 20;
        let mut y = view.y0() - (offset % 20) as i32;
        while y < view.y1() && line < self.0 {
            let color = if line % 2 == 0 {
                Token::Survol
            } else {
                Token::Selection
            };
            out.push(Item::Rect {
                rect: jaspe_geom::Rect::from_ltrb(view.x0(), y, view.x1(), y + 20),
                color,
            });
            y += 20;
            line += 1;
        }
    }
}

#[derive(Clone, Debug)]
struct Model {
    rows: Vec<Vec<Spec>>,
    width: u32,
    rtl: bool,
    /// Le générateur tire aussi des barres d'outils (sans elles, la suite
    /// tirée est celle des graines d'avant leur arrivée).
    tools: bool,
    /// Le générateur ouvre, change et parcourt aussi des menus (même règle).
    menus: bool,
    /// Le générateur tire aussi les widgets du bureau : zones de défilement
    /// (même règle).
    desk: bool,
    menu: Option<MenuModel>,
}

/// Élément de menu : libellé, raccourci, inactif, destructif.
#[derive(Clone, Copy, Debug)]
struct ItemSpec {
    text: usize,
    shortcut: Option<usize>,
    off: bool,
    danger: bool,
}

/// Ancre d'un menu : un point, ou le widget `k` de la rangée `r`.
#[derive(Clone, Copy, Debug)]
enum MenuAnchor {
    Point(i32, i32),
    Widget(usize, usize),
}

/// Menu ouvert : son premier élément ouvre un sous-menu, parfois ouvert ;
/// focus (couche, élément, anneau) relu de l'interface après chaque pas.
#[derive(Clone, Debug)]
struct MenuModel {
    anchor: MenuAnchor,
    items: Vec<ItemSpec>,
    sub: Option<Vec<ItemSpec>>,
    focus: Option<(usize, usize, bool)>,
}

const SHORTCUTS: [&str; 3] = ["Ctrl+X", "Entrée", "\u{5e9}+1"];

/// Menu vivant : racine et éléments du menu, puis du sous-menu.
#[derive(Clone, Debug, Default)]
struct MenuLive {
    layers: Vec<(WidgetId, Vec<WidgetId>)>,
}

fn add_items(
    ui: &mut Ui<'_, 'static>,
    menu: WidgetId,
    items: &[ItemSpec],
    sub: bool,
) -> Vec<WidgetId> {
    items
        .iter()
        .enumerate()
        .map(|(j, it)| {
            let id = if sub && j == 0 {
                Menu::add_submenu(ui, menu, Some("folder-open"), TEXTS[it.text]).unwrap()
            } else {
                let icon = if it.danger { Some("delete") } else { None };
                let sc = it.shortcut.map(|k| SHORTCUTS[k]);
                Menu::add_item(ui, menu, icon, TEXTS[it.text], sc).unwrap()
            };
            if it.danger {
                ui.update::<MenuItem, _>(id, |m, _| {
                    m.set_kind(ItemKind::Destructive);
                    (Reply::REPAINT, ())
                })
                .unwrap();
            }
            ui.set_disabled(id, it.off).unwrap();
            if j == 1 {
                Menu::add_separator(ui, menu).unwrap();
            }
            id
        })
        .collect()
}

/// Ouvre le menu de `m` (et son sous-menu) ; le focus est posé à part.
fn open_menu(ui: &mut Ui<'_, 'static>, rows: &[(WidgetId, Vec<Live>)], m: &MenuModel) -> MenuLive {
    let anchor = match m.anchor {
        MenuAnchor::Point(x, y) => Anchor::Point(Point::new(x, y)),
        MenuAnchor::Widget(r, k) => Anchor::Widget(rows[r].1[k].0),
    };
    let menu = Menu::open(ui, anchor, Placement::Below).unwrap();
    let items = add_items(ui, menu, &m.items, true);
    let mut live = MenuLive {
        layers: vec![(menu, items)],
    };
    if let Some(sub) = &m.sub {
        open_sub(ui, &mut live, sub);
    }
    live
}

fn open_sub(ui: &mut Ui<'_, 'static>, live: &mut MenuLive, sub: &[ItemSpec]) {
    let parent = live.layers[0].1[0];
    let mut work = ui.default_work();
    let m = Menu::open_submenu(ui, parent, &mut work).unwrap();
    let items = add_items(ui, m, sub, false);
    live.layers.truncate(1);
    live.layers.push((m, items));
}

fn focus_menu(ui: &mut Ui<'_, 'static>, live: &MenuLive, focus: Option<(usize, usize, bool)>) {
    if let Some((l, j, ring)) = focus {
        let mut work = ui.default_work();
        ui.set_focus(Some(live.layers[l].1[j]), ring, &mut work)
            .unwrap();
    }
}

fn random_items(rng: &mut Rng) -> Vec<ItemSpec> {
    (0..rng.below(3) + 2)
        .map(|_| ItemSpec {
            text: rng.below(TEXTS.len() as u64) as usize,
            shortcut: rng
                .coin()
                .then(|| rng.below(SHORTCUTS.len() as u64) as usize),
            off: rng.below(4) == 0,
            danger: rng.below(4) == 0,
        })
        .collect()
}

/// Relit l'état des menus après un pas : couches fermées (choix, Échap,
/// Tab), élément focalisé et son anneau.
fn read_back(ui: &Ui<'_, '_>, model: &mut Model, live: &mut Option<MenuLive>) {
    let Some(l) = live else { return };
    let open: Vec<WidgetId> = ui.layers().collect();
    l.layers.retain(|(m, _)| open.contains(m));
    let Some(mm) = &mut model.menu else { return };
    if l.layers.is_empty() {
        model.menu = None;
        *live = None;
        return;
    }
    if l.layers.len() < 2 {
        mm.sub = None;
    }
    mm.focus = ui.focused().and_then(|f| {
        l.layers.iter().enumerate().find_map(|(k, (_, items))| {
            let j = items.iter().position(|&i| i == f)?;
            Some((k, j, ui.state(f)?.focus_visible))
        })
    });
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

/// Widget vivant : identifiant, texte modifiable, outils d'une barre.
type Live = (WidgetId, Option<TextId>, Option<[WidgetId; 3]>);

fn add_spec(ui: &mut Ui<'_, 'static>, row: WidgetId, spec: Spec) -> Live {
    match spec {
        Spec::Label { text, title, style } => {
            let kind = if title { font::TITRE } else { font::CORPS };
            let id = Label::add(ui, row, TEXTS[text], kind, Token::Texte).unwrap();
            let t = ui.get::<Label>(id).unwrap().text();
            if style != 0 {
                ui.set_style(id, label_style(t, style)).unwrap();
            }
            (id, Some(t), None)
        }
        Spec::Button { text, primary } => {
            let kind = if primary {
                ButtonKind::Primary
            } else {
                ButtonKind::Normal
            };
            let id = Button::add(ui, row, TEXTS[text], kind, false).unwrap();
            let t = ui.get::<Button>(id).unwrap().label();
            (id, Some(t), None)
        }
        Spec::Check { text, on } => (CheckBox::add(ui, row, TEXTS[text], on).unwrap(), None, None),
        Spec::Field { value } => {
            let id = TextField::add(ui, row, "Nom", "Indice", VALUES[value]).unwrap();
            let t = ui.get::<TextField>(id).unwrap().text();
            (id, Some(t), None)
        }
        Spec::Tools { off } => {
            let bar = Toolbar::add(ui, row).unwrap();
            let tools = [
                Toolbar::add_directional_tool(ui, bar, "left", "right", "Précédent").unwrap(),
                Toolbar::add_tool(ui, bar, "up", "Dossier parent").unwrap(),
            ];
            Separator::add(ui, bar).unwrap();
            Toolbar::add_space(ui, bar).unwrap();
            let last = Toolbar::add_tool(ui, bar, "more", "Plus d'actions").unwrap();
            Toolbar::add_overflow(ui, bar, "Plus d'outils").unwrap();
            let tools = [tools[0], tools[1], last];
            for (k, &id) in tools.iter().enumerate() {
                if off & (1 << k) != 0 {
                    ui.set_disabled(id, true).unwrap();
                }
            }
            (bar, None, Some(tools))
        }
        Spec::Scroll {
            lines,
            virt,
            offset,
        } => {
            let id = if virt {
                ScrollArea::add_virtual(ui, row, Box::new(Bands(lines as i64))).unwrap()
            } else {
                let id = ScrollArea::add(ui, row).unwrap();
                for k in 0..lines {
                    Label::add(ui, id, TEXTS[k % TEXTS.len()], font::CORPS, Token::Texte).unwrap();
                }
                id
            };
            let st = Style {
                width: Dim::Px(Fixed::from_int(120)),
                height: Dim::Px(Fixed::from_int(72)),
                ..ui.style(id).unwrap()
            };
            ui.set_style(id, st).unwrap();
            ScrollArea::scroll_to(ui, id, offset).unwrap();
            (id, None, None)
        }
    }
}

/// Relit le décalage de chaque zone de défilement.
fn read_scrolls(ui: &Ui<'_, '_>, model: &mut Model, rows: &[(WidgetId, Vec<Live>)]) {
    for (specs, (_, live)) in model.rows.iter_mut().zip(rows) {
        for (spec, &(id, _, _)) in specs.iter_mut().zip(live) {
            if let Spec::Scroll { offset, .. } = spec {
                *offset = ui
                    .scroll(id)
                    .map_or_else(|| ui.get::<ScrollArea>(id).unwrap().offset(), |s| s.offset);
            }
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
    if let Some(mm) = &m.menu {
        let live = open_menu(&mut ui, &rows, mm);
        focus_menu(&mut ui, &live, mm.focus);
    }
    (ui, rows)
}

fn random_spec(rng: &mut Rng, tools: bool, desk: bool) -> Spec {
    let text = rng.below(TEXTS.len() as u64) as usize;
    let kinds = if desk {
        6
    } else if tools {
        5
    } else {
        4
    };
    match rng.below(kinds) {
        5 => Spec::Scroll {
            lines: rng.below(12) as usize + 1,
            virt: rng.coin(),
            offset: rng.below(300) as i64,
        },
        4 => Spec::Tools {
            off: rng.below(8) as u8,
        },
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
    run_checked(seed, steps, 1, env, false, false, false);
}

/// [`run`], comparé à une interface neuve à partir du pas `check_from`
/// seulement (les pas d'avant amènent l'état).
#[allow(clippy::fn_params_excessive_bools)]
fn run_checked(
    seed: u64,
    steps: usize,
    check_from: usize,
    env: &Env,
    tools: bool,
    menus: bool,
    desk: bool,
) {
    let mut rng = Rng::new(seed);
    let mut model = Model {
        rows: (0..3)
            .map(|_| (0..3).map(|_| random_spec(&mut rng, tools, desk)).collect())
            .collect(),
        width: 320,
        rtl: false,
        tools,
        menus,
        desk,
        menu: None,
    };
    let (mut ui, mut rows) = build(env, &model);
    let mut live: Option<MenuLive> = None;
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
        let kinds = if model.desk {
            12
        } else if model.menus {
            11
        } else {
            8
        };
        match rng.below(kinds) {
            0 | 1 if n > 0 => {
                // Texte d'une étiquette, d'un bouton ou d'un champ.
                let (id, t, _) = rows[r].1[k];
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
                    Spec::Check { .. } | Spec::Tools { .. } | Spec::Scroll { .. } => {}
                }
            }
            2 if n > 0 => {
                // Style d'une étiquette (parfois sans effet visible).
                let (id, t, _) = rows[r].1[k];
                if let (Spec::Label { style, .. }, Some(t)) = (&mut model.rows[r][k], t) {
                    *style = rng.below(3) as u8;
                    ui.set_style(id, label_style(t, *style)).unwrap();
                }
            }
            3 => model.width = rng.range_i32(200, 420) as u32,
            4 if n < 5 => {
                let spec = random_spec(&mut rng, model.tools, model.desk);
                model.rows[r].push(spec);
                let live = add_spec(&mut ui, rows[r].0, spec);
                rows[r].1.push(live);
            }
            5 if n > 0 => {
                // Un menu ancré à ce widget se ferme avec lui (une couche
                // sans ancre garde sa dernière place, qu'une interface
                // neuve ne connaît pas) ; les ancres suivantes glissent.
                if let Some(mm) = &mut model.menu
                    && let MenuAnchor::Widget(ar, ak) = &mut mm.anchor
                    && *ar == r
                {
                    if *ak == k {
                        let root = live.as_ref().unwrap().layers[0].0;
                        let mut work = ui.default_work();
                        ui.close_layer(root, &mut work).unwrap();
                        model.menu = None;
                        live = None;
                    } else if *ak > k {
                        *ak -= 1;
                    }
                }
                model.rows[r].remove(k);
                let (id, _, _) = rows[r].1.remove(k);
                ui.remove(id).unwrap();
            }
            6 => {
                model.rtl = !model.rtl;
                ui.set_direction(if model.rtl { Dir::Rtl } else { Dir::Ltr });
            }
            7 if n > 0 => {
                let (id, _, _) = rows[r].1[k];
                if let Spec::Check { on, .. } = &mut model.rows[r][k] {
                    *on = !*on;
                    let v = *on;
                    ui.update::<CheckBox, _>(id, |c, _| {
                        c.set_checked(v);
                        (Reply::REPAINT, ())
                    })
                    .unwrap();
                } else if let (Spec::Tools { off }, Some(tools)) =
                    (&mut model.rows[r][k], rows[r].1[k].2)
                {
                    // Un outil devient actif ou inactif.
                    let t = rng.below(3) as usize;
                    *off ^= 1 << t;
                    ui.set_disabled(tools[t], *off & (1 << t) != 0).unwrap();
                }
            }
            8 if model.menu.is_none() => {
                // Menu ouvert contre un widget ou à un point.
                let anchor = if n > 0 && rng.coin() {
                    MenuAnchor::Widget(r, k)
                } else {
                    MenuAnchor::Point(rng.range_i32(0, 420), rng.range_i32(0, HEIGHT as i32))
                };
                let mm = MenuModel {
                    anchor,
                    items: random_items(&mut rng),
                    sub: rng.coin().then(|| random_items(&mut rng)),
                    focus: None,
                };
                let l = open_menu(&mut ui, &rows, &mm);
                let mut work = ui.default_work();
                Menu::focus_first(&mut ui, l.layers.last().unwrap().0, rng.coin(), &mut work)
                    .unwrap();
                model.menu = Some(mm);
                live = Some(l);
            }
            8 | 9 if model.menu.is_some() => {
                // Une touche dans le menu.
                const KEYS: [Key; 9] = [
                    Key::Down,
                    Key::Up,
                    Key::Home,
                    Key::End,
                    Key::Escape,
                    Key::Enter,
                    Key::Right,
                    Key::Left,
                    Key::Tab,
                ];
                let key = KEYS[rng.below(KEYS.len() as u64) as usize];
                let mut work = ui.default_work();
                ui.dispatch(
                    Input::KeyDown(key, Mods::NONE),
                    &mut MemoryClipboard::default(),
                    &mut work,
                )
                .unwrap();
                ui.drain_actions().for_each(drop);
            }
            10 => {
                // Un élément change : libellé, état, ou le sous-menu s'ouvre.
                let (Some(mm), Some(l)) = (&mut model.menu, &mut live) else {
                    continue;
                };
                let layer = rng.below(l.layers.len() as u64) as usize;
                let specs = if layer == 0 {
                    &mut mm.items
                } else {
                    mm.sub.as_mut().unwrap()
                };
                let j = rng.below(specs.len() as u64) as usize;
                let id = l.layers[layer].1[j];
                match rng.below(3) {
                    0 => {
                        specs[j].text = rng.below(TEXTS.len() as u64) as usize;
                        let t = ui.get::<MenuItem>(id).unwrap().label();
                        ui.set_text(id, t, TEXTS[specs[j].text].as_bytes()).unwrap();
                    }
                    1 => {
                        specs[j].off = !specs[j].off;
                        ui.set_disabled(id, specs[j].off).unwrap();
                    }
                    _ if mm.sub.is_none() => {
                        let sub = random_items(&mut rng);
                        open_sub(&mut ui, l, &sub);
                        mm.sub = Some(sub);
                    }
                    _ => continue,
                }
            }
            11 if n > 0 => {
                // Une zone de défilement : molette, décalage demandé, ou
                // contenu qui grandit ou rétrécit.
                let (id, _, _) = rows[r].1[k];
                let Spec::Scroll { lines, virt, .. } = &mut model.rows[r][k] else {
                    continue;
                };
                match rng.below(3) {
                    0 => {
                        let c = ui.rect(id).unwrap();
                        let at = Point::new(c.x0() + 30, c.y0() + 30);
                        let dy = rng.range_i32(-60, 60);
                        let mut work = ui.default_work();
                        ui.dispatch(
                            Input::Wheel { at, dx: 0, dy },
                            &mut MemoryClipboard::default(),
                            &mut work,
                        )
                        .unwrap();
                    }
                    1 => ScrollArea::scroll_to(&mut ui, id, rng.below(400) as i64).unwrap(),
                    _ => {
                        let grow = rng.coin();
                        if grow && *lines < 14 {
                            *lines += 1;
                        } else if !grow && *lines > 1 {
                            *lines -= 1;
                        } else {
                            continue;
                        }
                        let n = *lines;
                        if *virt {
                            ui.update::<ScrollArea, _>(id, |a, _| {
                                a.content_mut::<Bands>().unwrap().0 = n as i64;
                                (Reply::REPAINT, ())
                            })
                            .unwrap();
                        } else if grow {
                            let t = TEXTS[(n - 1) % TEXTS.len()];
                            Label::add(&mut ui, id, t, font::CORPS, Token::Texte).unwrap();
                        } else {
                            let last = ui.children(id).last().unwrap();
                            ui.remove(last).unwrap();
                        }
                    }
                }
            }
            _ => continue,
        }
        frame_with(&mut ui, &mut rd, size(&model), &mut rng);
        read_back(&ui, &mut model, &mut live);
        read_scrolls(&ui, &mut model, &rows);
        if steps_done < check_from {
            continue;
        }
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
    // Les mêmes nombres de graines avec des barres d'outils tirées aussi
    // (graines à part : les contre-exemples gardés restent reproduits).
    for seed in 0..seeds {
        run_checked(0x7001_0000 + seed, steps, 1, &env, true, false, false);
    }
    // Avec des menus, des sous-menus et le clavier dans les couches.
    for seed in 0..seeds {
        run_checked(0x3e40_0000 + seed, steps, 1, &env, true, true, false);
    }
    // Avec les widgets du bureau : zones de défilement.
    for seed in 0..seeds {
        run_checked(0xde50_0000 + seed, steps, 1, &env, true, true, true);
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
///
/// Sans leur correction, elles échouent aux pas 3 et 19 ; même réduites à
/// ces pas, elles dépassent 15 minutes sous Miri. Leurs versions réduites,
/// tuées chacune par le retrait de sa correction, y passent à leur place.
#[test]
#[cfg_attr(
    miri,
    ignore = "plus de 15 min sous Miri ; sous Miri, a_direction_change_redraws_every_text et an_exhausted_widening_draws_kept_lists_in_their_clip"
)]
fn incremental_counterexamples_stay_fixed() {
    let env = Env::new();
    for seed in [0x1ac5_0008, 0x1ac5_0095] {
        run(seed, 40, &env);
    }
}

/// Hauteur des fenêtres des contre-exemples réduits : leur contenu y tient,
/// et chaque rendu sous Miri coûte deux fois moins qu'à 360 px.
const SHORT: u32 = 160;

/// Écart au pixel entre l'écran tenu par les dégâts et une interface
/// neuve, après : `model` posé à `from` px, puis élargi à `model.width`
/// par un passage épuisé au budget `budget`, l'écran dessiné entre-temps,
/// et un passage complet.
fn widened(env: &Env, model: &Model, from: u32, budget: u64) -> usize {
    let (mut ui, _) = build(env, model);
    let mut rd = env.renderer(420, SHORT, Theme::Light);
    let mut work = ui.default_work();
    ui.frame(Size::new(from, SHORT), &mut work).unwrap();
    rd.draw(&mut ui);
    let size = Size::new(model.width, SHORT);
    let mut work = Work::new(budget);
    if ui.frame(size, &mut work).is_err() {
        rd.draw(&mut ui);
    }
    let mut work = ui.default_work();
    ui.frame(size, &mut work).unwrap();
    rd.draw(&mut ui);
    let (mut fresh, _) = build(env, model);
    let mut work = fresh.default_work();
    fresh.frame(size, &mut work).unwrap();
    let mut whole = env.renderer(420, SHORT, Theme::Light);
    whole.draw_all(&fresh);
    rd.diff_in(&whole, size)
}

/// Contre-exemple 0x1ac5_0095 réduit : la fenêtre de 213 px s'élargit à
/// 343 px par un passage épuisé, l'écran est dessiné entre-temps ; la
/// liste gardée se dessine dans le rognage avec lequel elle l'a été.
#[test]
#[cfg_attr(
    miri,
    ignore = "contre-exemple réduit entre 125 et 175 s sous Miri selon la charge, au ras du plafond de 150 s ; sur l'hôte ; sous Miri, a_direction_change_redraws_every_text"
)]
fn an_exhausted_widening_draws_kept_lists_in_their_clip() {
    let env = Env::new();
    let model = Model {
        rows: vec![
            vec![Spec::Button {
                text: 3,
                primary: false,
            }],
            vec![
                Spec::Label {
                    text: 3,
                    title: false,
                    style: 1,
                },
                Spec::Check { text: 7, on: false },
                Spec::Field { value: 3 },
            ],
            vec![
                Spec::Button {
                    text: 5,
                    primary: true,
                },
                Spec::Button {
                    text: 1,
                    primary: true,
                },
                Spec::Field { value: 0 },
            ],
        ],
        width: 343,
        rtl: false,
        tools: false,
        menus: false,
        desk: false,
        menu: None,
    };
    // Sans la correction, tout budget de 61 à 791 pas échoue (256 pixels) :
    // les deux bouts et le milieu, un seul sous Miri.
    let budgets: &[u64] = if cfg!(miri) { &[400] } else { &[61, 400, 791] };
    for &b in budgets {
        assert_eq!(widened(&env, &model, 213, b), 0, "budget {b}");
    }
}

/// Contre-exemple 0x1ac5_0008 réduit : un champ vide (son indice) et une
/// étiquette mixte ; le sens de l'interface change, l'écran tenu par les
/// dégâts égale une interface neuve construite en droite-à-gauche (le
/// sens fait partie de l'élément de texte).
#[test]
fn a_direction_change_redraws_every_text() {
    let env = Env::new();
    let mut model = Model {
        rows: vec![vec![
            Spec::Field { value: 1 },
            Spec::Label {
                text: 5,
                title: false,
                style: 0,
            },
        ]],
        width: 240,
        rtl: false,
        tools: false,
        menus: false,
        desk: false,
        menu: None,
    };
    let (mut ui, _) = build(&env, &model);
    let size = Size::new(model.width, SHORT);
    // Sous Miri, des écrans de la largeur de l'interface : les 180 pixels
    // de plus à droite y coûtaient, à chacun des trois rendus.
    let screen_w = if cfg!(miri) { model.width } else { 420 };
    let mut rd = env.renderer(screen_w, SHORT, Theme::Light);
    let mut work = ui.default_work();
    ui.frame(size, &mut work).unwrap();
    rd.draw(&mut ui);
    model.rtl = true;
    ui.set_direction(Dir::Rtl);
    let mut work = ui.default_work();
    ui.frame(size, &mut work).unwrap();
    rd.draw(&mut ui);
    let (mut fresh, _) = build(&env, &model);
    let mut work = fresh.default_work();
    fresh.frame(size, &mut work).unwrap();
    let mut whole = env.renderer(screen_w, SHORT, Theme::Light);
    whole.draw_all(&fresh);
    assert_eq!(rd.diff_in(&whole, size), 0);
}
