//! Infobulle (`.infobulle` de `design/mockups/composants.html`) : une
//! surface flottante `eleve` à pans, contour `bordure_forte`, strate de 2 px,
//! avec le libellé d'un widget (un bouton à icône seule se nomme par là).
//!
//! L'infobulle est une couche passive de [`Ui::open_tip`] : elle ne prend ni
//! le pointeur, ni le focus, ni la tabulation. [`Tips`] décide quand la
//! montrer : tout de suite quand le focus clavier est sur un widget qui en a
//! une, après un survol immobile de [`Tips::DELAY_MS`] au pointeur. Un clic,
//! une touche ou Échap la ferme ; elle ne revient pas tant que le même widget
//! la gardait (Échap la masque jusqu'à ce que le focus ou le pointeur parte).
//! Sans animation : elle apparaît et disparaît, opaque.

use alloc::string::String;

use jaspe_geom::Fixed;
use jaspe_theme::{Token, font, pan, strate};
use jaspe_ui::{
    Anchor, Axis, DisplayList, Edges, Item, Kind, PaintCx, Placement, Role, Space, Style, Ui,
    Widget, WidgetId,
};

use crate::{Label, look};

/// Largeur maximale d'une infobulle (unités) : au-delà, le texte passe à
/// la ligne.
const MAX_WIDTH: i32 = 320;

fn narrow(v: u32) -> u8 {
    u8::try_from(v).unwrap_or(u8::MAX)
}

/// Fond d'une infobulle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tip;

impl Widget for Tip {
    fn role(&self) -> Role {
        Role::Group
    }

    fn paint(&mut self, cx: &mut PaintCx<'_, '_, '_>, out: &mut DisplayList) {
        let r = cx.rect();
        let p = narrow(pan::SURFACE_FLOTTANTE);
        out.push(Item::Strate {
            rect: r,
            pan: p,
            offset: narrow(strate::SURFACE_FLOTTANTE),
        });
        out.push(Item::Pan {
            rect: r,
            pan: p,
            color: Token::Eleve,
        });
        out.push(Item::PanRing {
            rect: r,
            pan: p,
            width: look::BORDER,
            color: Token::BordureForte,
        });
    }
}

/// Qui montre l'infobulle de quel widget, et quand.
#[derive(Clone, Debug, Default)]
pub struct Tips {
    /// Le widget dont l'infobulle est ouverte.
    shown: Option<WidgetId>,
    /// Le widget survolé et depuis quand (ms).
    hovering: Option<(WidgetId, u64)>,
    /// Le widget dont l'infobulle a été fermée par une entrée : elle ne
    /// revient pas tant qu'il reste la cible.
    dismissed: Option<WidgetId>,
}

impl Tips {
    /// Survol immobile avant l'infobulle d'un widget (ms).
    pub const DELAY_MS: u64 = 500;

    /// Un survol attend son délai : le bureau doit se réveiller pour le
    /// suivre.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.hovering.is_some() && self.shown.is_none()
    }

    /// Remet l'infobulle au point voulu à l'heure `now` (ms) : ouvre,
    /// change ou ferme. `true` si l'interface a changé.
    pub fn update(&mut self, ui: &mut Ui<'_, '_>, now: u64) -> bool {
        // Fermée par une entrée (clic, touche, Échap) : on s'en souvient.
        if let Some(w) = self.shown
            && ui.tip().is_none()
        {
            self.shown = None;
            self.dismissed = Some(w);
        }
        let want = self.target(ui, now);
        if self.dismissed.is_some() && self.dismissed != want {
            self.dismissed = None;
        }
        let want = want.filter(|w| self.dismissed != Some(*w));
        if want == self.shown {
            return false;
        }
        ui.close_tip();
        self.shown = None;
        let Some(w) = want else {
            return true;
        };
        let Some(text) = ui
            .tip_text(w)
            .map(|t| String::from_utf8_lossy(t).into_owned())
        else {
            return true;
        };
        if Self::open(ui, w, &text).is_ok() {
            self.shown = Some(w);
        }
        true
    }

    /// Le widget visé : celui qui a le focus clavier, sinon celui que le
    /// pointeur survole depuis assez longtemps.
    fn target(&mut self, ui: &Ui<'_, '_>, now: u64) -> Option<WidgetId> {
        let keyboard = ui
            .focused()
            .filter(|f| ui.state(*f).is_some_and(|s| s.focus_visible))
            .filter(|f| ui.tip_text(*f).is_some());
        let hovered = ui.hovered().filter(|h| ui.tip_text(*h).is_some());
        match hovered {
            None => self.hovering = None,
            Some(h) => {
                if self.hovering.map(|(w, _)| w) != Some(h) {
                    self.hovering = Some((h, now));
                }
            }
        }
        if keyboard.is_some() {
            return keyboard;
        }
        self.hovering
            .filter(|(_, since)| now.saturating_sub(*since) >= Self::DELAY_MS)
            .map(|(w, _)| w)
    }

    fn open(ui: &mut Ui<'_, '_>, anchor: WidgetId, text: &str) -> Result<(), jaspe_ui::UiError> {
        let style = Style {
            max_width: Fixed::from_int(MAX_WIDTH),
            padding: Edges {
                start: Space::S,
                end: Space::S,
                top: Space::Xs,
                bottom: Space::Xs,
            },
            ..Style::new(Kind::Stack(Axis::Horizontal))
        };
        let tip = ui.open_tip(Anchor::Widget(anchor), Placement::Below, style, Tip)?;
        if let Err(e) = Label::add(ui, tip, text, font::LEGENDE, Token::Texte) {
            ui.close_tip();
            return Err(e);
        }
        Ok(())
    }
}
