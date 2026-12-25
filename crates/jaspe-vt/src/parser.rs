//! Analyseur des séquences VT/xterm : la machine d'états de Paul Williams
//! (« A parser for DEC's ANSI-compatible video terminals »), décodage UTF-8
//! compris, écrite pour Jaspe à la place de la crate `vte` qu'emploie
//! rustty-vt. Même forme que `vte::Perform`, pour que le reste de la crate
//! recopiée n'ait pas à changer.
//!
//! Tout est borné : au plus [`MAX_PARAMS`] paramètres numériques (au-delà,
//! la séquence est marquée « ignorée »), [`MAX_INTERMEDIATES`] octets
//! intermédiaires, [`MAX_OSC_BYTES`] octets de chaîne OSC (le reste est
//! perdu) et [`MAX_OSC_PARAMS`] champs OSC. Aucune entrée, même hostile,
//! ne fait grossir l'analyseur ni ne le fait paniquer.

/// Paramètres numériques d'une séquence CSI ou DCS, au plus.
pub const MAX_PARAMS: usize = 32;
/// Octets intermédiaires d'une séquence, au plus.
pub const MAX_INTERMEDIATES: usize = 2;
/// Octets d'une chaîne OSC gardés, au plus.
pub const MAX_OSC_BYTES: usize = 4096;
/// Champs d'une chaîne OSC (séparés par `;`), au plus ; le dernier garde
/// les `;` suivants.
pub const MAX_OSC_PARAMS: usize = 16;

/// Ce que l'analyseur reconnaît, livré au terminal. Chaque méthode ne fait
/// rien par défaut.
pub trait Perform {
    /// Caractère à afficher.
    fn print(&mut self, _c: char) {}
    /// Caractère de contrôle C0 (BEL, BS, HT, LF…).
    fn execute(&mut self, _byte: u8) {}
    /// Début d'une chaîne DCS.
    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {}
    /// Octet d'une chaîne DCS.
    fn put(&mut self, _byte: u8) {}
    /// Fin d'une chaîne DCS.
    fn unhook(&mut self) {}
    /// Chaîne OSC, coupée à chaque `;` ; `bell_terminated` si BEL l'a
    /// terminée (plutôt que ST).
    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {}
    /// Séquence CSI ; `ignore` si des paramètres ou intermédiaires ont été
    /// perdus faute de place.
    fn csi_dispatch(
        &mut self,
        _params: &Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
    }
    /// Séquence d'échappement simple (ESC suivi d'un octet final).
    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {}
}

/// Paramètres d'une séquence : des groupes séparés par `;`, chacun fait
/// d'une ou plusieurs valeurs séparées par `:` (sous-paramètres, comme
/// `38:2::255:0:0`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    values: [u16; MAX_PARAMS],
    /// Nombre de valeurs dans chaque groupe, aux rangs `0..groups`.
    group_lens: [u8; MAX_PARAMS],
    len: usize,
    groups: usize,
    /// Valeurs du groupe en cours (pas encore fermé).
    open: u8,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            values: [0; MAX_PARAMS],
            group_lens: [0; MAX_PARAMS],
            len: 0,
            groups: 0,
            open: 0,
        }
    }
}

impl Params {
    /// Nombre de groupes.
    #[allow(
        clippy::misnamed_getters,
        reason = "comme `vte` : la longueur compte les groupes, pas les valeurs"
    )]
    pub fn len(&self) -> usize {
        self.groups
    }

    /// Aucun paramètre.
    pub fn is_empty(&self) -> bool {
        self.groups == 0
    }

    /// Les groupes, chacun sa tranche de valeurs.
    pub fn iter(&self) -> ParamsIter<'_> {
        ParamsIter {
            params: self,
            group: 0,
            at: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
        self.groups = 0;
        self.open = 0;
    }

    fn is_full(&self) -> bool {
        self.len >= MAX_PARAMS
    }

    /// Ajoute une valeur au groupe en cours ; `false` s'il n'y a plus de
    /// place.
    fn push(&mut self, value: u16) -> bool {
        let Some(slot) = self.values.get_mut(self.len) else {
            return false;
        };
        *slot = value;
        self.len = self.len.saturating_add(1);
        self.open = self.open.saturating_add(1);
        true
    }

    /// Ferme le groupe en cours.
    fn close_group(&mut self) {
        if let Some(slot) = self.group_lens.get_mut(self.groups) {
            *slot = self.open;
            self.groups = self.groups.saturating_add(1);
        }
        self.open = 0;
    }
}

/// Parcours des groupes de [`Params`].
pub struct ParamsIter<'a> {
    params: &'a Params,
    group: usize,
    at: usize,
}

impl<'a> Iterator for ParamsIter<'a> {
    type Item = &'a [u16];

    fn next(&mut self) -> Option<&'a [u16]> {
        if self.group >= self.params.groups {
            return None;
        }
        let n = usize::from(*self.params.group_lens.get(self.group)?);
        let end = self.at.saturating_add(n);
        let slice = self.params.values.get(self.at..end)?;
        self.group = self.group.saturating_add(1);
        self.at = end;
        Some(slice)
    }
}

/// État de la machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    DcsPassthrough,
    DcsIgnore,
    OscString,
    SosPmApcString,
}

/// Décodage UTF-8 en cours : valeur accumulée, octets de suite attendus,
/// bornes du prochain octet de suite (Unicode, table 3-7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Utf8 {
    code: u32,
    need: u8,
    lower: u8,
    upper: u8,
}

/// L'analyseur. Il garde son état entre deux appels à [`Parser::advance`] :
/// une séquence peut arriver en morceaux.
#[derive(Clone, Debug)]
pub struct Parser {
    state: State,
    params: Params,
    /// Valeur numérique en cours de lecture.
    value: u16,
    /// Des chiffres ou séparateurs ont été lus depuis le début de la
    /// séquence.
    digits: bool,
    intermediates: [u8; MAX_INTERMEDIATES],
    intermediate_len: usize,
    ignoring: bool,
    osc: [u8; MAX_OSC_BYTES],
    osc_len: usize,
    /// Fin (exclue) de chaque champ OSC fermé.
    osc_ends: [usize; MAX_OSC_PARAMS],
    osc_fields: usize,
    utf8: Utf8,
}

/// La dernière chaîne lue (titre, adresse) reste dans le tampon de
/// l'analyseur : effacée avec lui.
impl Drop for Parser {
    fn drop(&mut self) {
        jaspe_wipe::zero(&mut self.osc);
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    /// Analyseur au repos.
    pub fn new() -> Self {
        Self {
            state: State::Ground,
            params: Params::default(),
            value: 0,
            digits: false,
            intermediates: [0; MAX_INTERMEDIATES],
            intermediate_len: 0,
            ignoring: false,
            osc: [0; MAX_OSC_BYTES],
            osc_len: 0,
            osc_ends: [0; MAX_OSC_PARAMS],
            osc_fields: 0,
            utf8: Utf8::default(),
        }
    }

    /// Lit `bytes` et livre à `perform` ce qu'ils disent.
    pub fn advance<P: Perform>(&mut self, perform: &mut P, bytes: &[u8]) {
        let mut i = 0;
        while let Some(&byte) = bytes.get(i) {
            // Chemin rapide : une suite d'ASCII imprimable hors séquence.
            if self.state == State::Ground && self.utf8.need == 0 && (0x20..0x7F).contains(&byte) {
                perform.print(char::from(byte));
                i = i.saturating_add(1);
                continue;
            }
            self.byte(perform, byte);
            i = i.saturating_add(1);
        }
    }

    fn byte<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        if self.state == State::Ground {
            self.ground(perform, byte);
            return;
        }
        // Transitions de partout : CAN et SUB annulent, ESC recommence.
        match byte {
            0x18 | 0x1A => {
                self.leave(perform, false);
                perform.execute(byte);
                self.state = State::Ground;
                return;
            }
            0x1B => {
                self.leave(perform, true);
                self.enter_escape();
                return;
            }
            _ => {}
        }
        match self.state {
            State::Ground => {}
            State::Escape => self.escape(perform, byte),
            State::EscapeIntermediate => match byte {
                0x00..=0x1F => perform.execute(byte),
                0x20..=0x2F => self.collect(byte),
                0x30..=0x7E => {
                    perform.esc_dispatch(self.intermediates(), self.ignoring, byte);
                    self.state = State::Ground;
                }
                _ => {}
            },
            State::CsiEntry | State::CsiParam => self.csi_param(perform, byte),
            State::CsiIntermediate => match byte {
                0x00..=0x1F => perform.execute(byte),
                0x20..=0x2F => self.collect(byte),
                0x30..=0x3F => self.state = State::CsiIgnore,
                0x40..=0x7E => self.csi_dispatch(perform, byte),
                _ => {}
            },
            State::CsiIgnore => match byte {
                0x00..=0x1F => perform.execute(byte),
                0x40..=0x7E => self.state = State::Ground,
                _ => {}
            },
            State::DcsEntry | State::DcsParam => self.dcs_param(perform, byte),
            State::DcsIntermediate => match byte {
                0x20..=0x2F => self.collect(byte),
                0x30..=0x3F => self.state = State::DcsIgnore,
                0x40..=0x7E => self.hook(perform, byte),
                _ => {}
            },
            State::DcsPassthrough => {
                if byte != 0x7F {
                    perform.put(byte);
                }
            }
            State::DcsIgnore | State::SosPmApcString => {}
            State::OscString => self.osc_byte(perform, byte),
        }
    }

    /// Sortie d'une chaîne par ESC (`finish`), CAN ou SUB : une chaîne
    /// OSC terminée par ESC est livrée, une chaîne DCS est close.
    fn leave<P: Perform>(&mut self, perform: &mut P, finish: bool) {
        match self.state {
            State::OscString if finish => self.osc_dispatch(perform, false),
            State::DcsPassthrough => perform.unhook(),
            _ => {}
        }
    }

    fn enter_escape(&mut self) {
        self.state = State::Escape;
        self.clear();
    }

    fn clear(&mut self) {
        self.params.clear();
        self.value = 0;
        self.digits = false;
        self.intermediate_len = 0;
        self.ignoring = false;
    }

    fn intermediates(&self) -> &[u8] {
        self.intermediates
            .get(..self.intermediate_len)
            .unwrap_or(&[])
    }

    fn collect(&mut self, byte: u8) {
        match self.intermediates.get_mut(self.intermediate_len) {
            Some(slot) => {
                *slot = byte;
                self.intermediate_len = self.intermediate_len.saturating_add(1);
            }
            None => self.ignoring = true,
        }
    }

    fn ground<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        if self.utf8.need > 0 {
            if (self.utf8.lower..=self.utf8.upper).contains(&byte) {
                self.utf8.code = (self.utf8.code << 6) | u32::from(byte & 0x3F);
                self.utf8.need = self.utf8.need.saturating_sub(1);
                (self.utf8.lower, self.utf8.upper) = (0x80, 0xBF);
                if self.utf8.need == 0 {
                    // Le caractère ne reste pas dans l'analyseur.
                    let code = core::mem::take(&mut self.utf8).code;
                    perform.print(char::from_u32(code).unwrap_or('\u{FFFD}'));
                }
                return;
            }
            // Séquence interrompue : son début vaut un caractère de
            // remplacement, et l'octet est relu pour lui-même.
            self.utf8.need = 0;
            perform.print('\u{FFFD}');
        }
        match byte {
            0x1B => self.enter_escape(),
            0x00..=0x1F => perform.execute(byte),
            0x20..=0x7E => perform.print(char::from(byte)),
            0x7F => {}
            _ => self.utf8_start(perform, byte),
        }
    }

    fn utf8_start<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        let (need, lower, upper, mask) = match byte {
            0xC2..=0xDF => (1, 0x80, 0xBF, 0x1F),
            0xE0 => (2, 0xA0, 0xBF, 0x0F),
            0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80, 0xBF, 0x0F),
            0xED => (2, 0x80, 0x9F, 0x0F),
            0xF0 => (3, 0x90, 0xBF, 0x07),
            0xF1..=0xF3 => (3, 0x80, 0xBF, 0x07),
            0xF4 => (3, 0x80, 0x8F, 0x07),
            _ => {
                perform.print('\u{FFFD}');
                return;
            }
        };
        self.utf8 = Utf8 {
            code: u32::from(byte & mask),
            need,
            lower,
            upper,
        };
    }

    fn escape<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        match byte {
            0x00..=0x1F => perform.execute(byte),
            0x20..=0x2F => {
                self.collect(byte);
                self.state = State::EscapeIntermediate;
            }
            b'[' => self.state = State::CsiEntry,
            b']' => {
                self.osc_len = 0;
                self.osc_fields = 0;
                self.state = State::OscString;
            }
            b'P' => self.state = State::DcsEntry,
            b'X' | b'^' | b'_' => self.state = State::SosPmApcString,
            0x30..=0x7E => {
                perform.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground;
            }
            _ => {}
        }
    }

    /// Lit un chiffre ou un séparateur de paramètres.
    fn param(&mut self, byte: u8) {
        self.digits = true;
        match byte {
            b';' | b':' => {
                self.finish_value();
                if byte == b';' {
                    self.params.close_group();
                }
            }
            _ => {
                self.value = self
                    .value
                    .saturating_mul(10)
                    .saturating_add(u16::from(byte.wrapping_sub(b'0')));
            }
        }
    }

    /// Range la valeur en cours ; plus de place : la séquence est ignorée.
    fn finish_value(&mut self) {
        if self.params.is_full() || !self.params.push(self.value) {
            self.ignoring = true;
        }
        self.value = 0;
    }

    /// Fin des paramètres : la dernière valeur et son groupe.
    fn finish_params(&mut self) {
        if self.digits {
            self.finish_value();
            self.params.close_group();
        }
    }

    fn csi_param<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        let entry = self.state == State::CsiEntry;
        match byte {
            0x00..=0x1F => perform.execute(byte),
            0x30..=0x3B => {
                self.param(byte);
                self.state = State::CsiParam;
            }
            0x3C..=0x3F if entry => {
                self.collect(byte);
                self.state = State::CsiParam;
            }
            0x3C..=0x3F => self.state = State::CsiIgnore,
            0x20..=0x2F => {
                self.collect(byte);
                self.state = State::CsiIntermediate;
            }
            0x40..=0x7E => self.csi_dispatch(perform, byte),
            _ => {}
        }
    }

    fn csi_dispatch<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        self.finish_params();
        perform.csi_dispatch(
            &self.params,
            self.intermediates
                .get(..self.intermediate_len)
                .unwrap_or(&[]),
            self.ignoring,
            char::from(byte),
        );
        self.state = State::Ground;
    }

    fn dcs_param<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        let entry = self.state == State::DcsEntry;
        match byte {
            0x30..=0x3B => {
                self.param(byte);
                self.state = State::DcsParam;
            }
            0x3C..=0x3F if entry => {
                self.collect(byte);
                self.state = State::DcsParam;
            }
            0x3C..=0x3F => self.state = State::DcsIgnore,
            0x20..=0x2F => {
                self.collect(byte);
                self.state = State::DcsIntermediate;
            }
            0x40..=0x7E => self.hook(perform, byte),
            _ => {}
        }
    }

    fn hook<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        self.finish_params();
        perform.hook(
            &self.params,
            self.intermediates
                .get(..self.intermediate_len)
                .unwrap_or(&[]),
            self.ignoring,
            char::from(byte),
        );
        self.state = State::DcsPassthrough;
    }

    fn osc_byte<P: Perform>(&mut self, perform: &mut P, byte: u8) {
        match byte {
            0x07 => {
                self.osc_dispatch(perform, true);
                self.state = State::Ground;
            }
            0x00..=0x1F => {}
            b';' if self.osc_fields < MAX_OSC_PARAMS.saturating_sub(1) => {
                if let Some(end) = self.osc_ends.get_mut(self.osc_fields) {
                    *end = self.osc_len;
                    self.osc_fields = self.osc_fields.saturating_add(1);
                }
            }
            _ => {
                if let Some(slot) = self.osc.get_mut(self.osc_len) {
                    *slot = byte;
                    self.osc_len = self.osc_len.saturating_add(1);
                }
            }
        }
    }

    fn osc_dispatch<P: Perform>(&mut self, perform: &mut P, bell: bool) {
        let mut fields: [&[u8]; MAX_OSC_PARAMS] = [&[]; MAX_OSC_PARAMS];
        let mut start = 0;
        let closed = self.osc_ends.get(..self.osc_fields).unwrap_or(&[]);
        let ends = closed.iter().copied().chain(core::iter::once(self.osc_len));
        let mut n = 0;
        for (slot, end) in fields.iter_mut().zip(ends) {
            *slot = self.osc.get(start..end).unwrap_or(&[]);
            start = end;
            n += 1;
        }
        perform.osc_dispatch(fields.get(..n).unwrap_or(&[]), bell);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    /// Ce que l'analyseur a livré, en texte lisible.
    #[derive(Default)]
    struct Log(Vec<String>);

    impl Perform for Log {
        fn print(&mut self, c: char) {
            // Les caractères voisins se regroupent.
            if let Some(last) = self.0.last_mut()
                && let Some(rest) = last.strip_prefix("print ")
            {
                let mut s = String::from(rest);
                s.push(c);
                *last = format!("print {s}");
                return;
            }
            self.0.push(format!("print {c}"));
        }
        fn execute(&mut self, byte: u8) {
            self.0.push(format!("exec {byte:02x}"));
        }
        fn hook(&mut self, params: &Params, inter: &[u8], ignore: bool, action: char) {
            let p: Vec<Vec<u16>> = params.iter().map(<[u16]>::to_vec).collect();
            self.0
                .push(format!("hook {p:?} {inter:?} {ignore} {action}"));
        }
        fn put(&mut self, byte: u8) {
            self.0.push(format!("put {byte:02x}"));
        }
        fn unhook(&mut self) {
            self.0.push(String::from("unhook"));
        }
        fn osc_dispatch(&mut self, params: &[&[u8]], bell: bool) {
            let p: Vec<String> = params
                .iter()
                .map(|f| String::from_utf8_lossy(f).into_owned())
                .collect();
            self.0.push(format!("osc {p:?} {bell}"));
        }
        fn csi_dispatch(&mut self, params: &Params, inter: &[u8], ignore: bool, action: char) {
            let p: Vec<Vec<u16>> = params.iter().map(<[u16]>::to_vec).collect();
            self.0
                .push(format!("csi {p:?} {inter:?} {ignore} {action}"));
        }
        fn esc_dispatch(&mut self, inter: &[u8], ignore: bool, byte: u8) {
            self.0
                .push(format!("esc {inter:?} {ignore} {}", char::from(byte)));
        }
    }

    fn parse(bytes: &[u8]) -> Vec<String> {
        let mut log = Log::default();
        Parser::new().advance(&mut log, bytes);
        log.0
    }

    /// Chaque découpe de `bytes` en deux morceaux livre la même chose.
    fn parse_split(bytes: &[u8]) -> Vec<String> {
        let whole = parse(bytes);
        for cut in 0..=bytes.len() {
            let mut log = Log::default();
            let mut p = Parser::new();
            p.advance(&mut log, &bytes[..cut]);
            p.advance(&mut log, &bytes[cut..]);
            assert_eq!(log.0, whole, "coupé à {cut}");
        }
        whole
    }

    #[test]
    fn plain_text_is_printed() {
        assert_eq!(parse(b"abc"), vec!["print abc"]);
    }

    #[test]
    fn c0_controls_are_executed() {
        assert_eq!(
            parse(b"a\r\n\x07\x08\tb"),
            vec![
                "print a", "exec 0d", "exec 0a", "exec 07", "exec 08", "exec 09", "print b"
            ]
        );
    }

    #[test]
    fn del_is_ignored_in_ground() {
        assert_eq!(parse(b"a\x7fb"), vec!["print ab"]);
    }

    #[test]
    fn utf8_is_decoded_even_across_calls() {
        assert_eq!(parse_split("é漢😀".as_bytes()), vec!["print é漢😀"]);
    }

    #[test]
    fn invalid_utf8_becomes_replacement_characters() {
        // Octet de suite isolé, début sans suite, surlong, au-delà de U+10FFFF,
        // demi-paire de substitution.
        assert_eq!(parse(b"\x80a"), vec!["print \u{FFFD}a"]);
        assert_eq!(parse(b"\xC3a"), vec!["print \u{FFFD}a"]);
        assert_eq!(parse(b"\xC0\xAF"), vec!["print \u{FFFD}\u{FFFD}"]);
        assert_eq!(
            parse(b"\xF4\x90\x80\x80"),
            vec!["print \u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}"]
        );
        assert_eq!(
            parse(b"\xED\xA0\x80"),
            vec!["print \u{FFFD}\u{FFFD}\u{FFFD}"]
        );
        // Une séquence interrompue par un contrôle : le contrôle passe.
        assert_eq!(parse(b"\xE2\x82\n"), vec!["print \u{FFFD}", "exec 0a"]);
        assert_eq!(
            parse(b"\xE2\x82\x1b[m"),
            vec!["print \u{FFFD}", "csi [] [] false m"]
        );
    }

    #[test]
    fn csi_parameters_and_groups() {
        assert_eq!(parse(b"\x1b[m"), vec!["csi [] [] false m"]);
        assert_eq!(parse(b"\x1b[1;31m"), vec!["csi [[1], [31]] [] false m"]);
        assert_eq!(parse(b"\x1b[;5H"), vec!["csi [[0], [5]] [] false H"]);
        assert_eq!(parse(b"\x1b[3;H"), vec!["csi [[3], [0]] [] false H"]);
        assert_eq!(
            parse_split(b"\x1b[38:2::255:128:0m"),
            vec!["csi [[38, 2, 0, 255, 128, 0]] [] false m"]
        );
        assert_eq!(
            parse(b"\x1b[38;5;196m"),
            vec!["csi [[38], [5], [196]] [] false m"]
        );
    }

    #[test]
    fn csi_private_markers_and_intermediates() {
        assert_eq!(
            parse_split(b"\x1b[?1049h"),
            vec!["csi [[1049]] [63] false h"]
        );
        assert_eq!(parse(b"\x1b[>c"), vec!["csi [] [62] false c"]);
        assert_eq!(parse(b"\x1b[2 q"), vec!["csi [[2]] [32] false q"]);
        // Un marqueur privé au milieu des paramètres : séquence perdue.
        assert_eq!(parse(b"\x1b[1?2hX"), vec!["print X"]);
    }

    #[test]
    fn huge_numbers_saturate() {
        assert_eq!(
            parse(b"\x1b[99999999999;70000H"),
            vec!["csi [[65535], [65535]] [] false H"]
        );
    }

    #[test]
    fn too_many_parameters_mark_the_sequence_ignored() {
        let mut seq = b"\x1b[".to_vec();
        for _ in 0..40 {
            seq.extend_from_slice(b"1;");
        }
        seq.push(b'm');
        let out = parse(&seq);
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with("true m"), "{out:?}");
    }

    #[test]
    fn controls_inside_a_csi_are_executed() {
        assert_eq!(
            parse(b"\x1b[1\n2H"),
            vec!["exec 0a", "csi [[12]] [] false H"]
        );
    }

    #[test]
    fn can_and_sub_abort_a_sequence() {
        assert_eq!(parse(b"\x1b[12\x18Hx"), vec!["exec 18", "print Hx"]);
        assert_eq!(parse(b"\x1b]0;t\x1ay"), vec!["exec 1a", "print y"]);
    }

    #[test]
    fn escape_sequences() {
        assert_eq!(
            parse(b"\x1b7\x1b8"),
            vec!["esc [] false 7", "esc [] false 8"]
        );
        assert_eq!(parse_split(b"\x1b(0"), vec!["esc [40] false 0"]);
        assert_eq!(parse(b"\x1bM"), vec!["esc [] false M"]);
        // ESC au milieu d'une séquence : la nouvelle commence.
        assert_eq!(parse(b"\x1b[1\x1b[2m"), vec!["csi [[2]] [] false m"]);
    }

    #[test]
    fn osc_ends_with_bel_or_st() {
        assert_eq!(
            parse_split(b"\x1b]0;titre \xC3\xA9\x07"),
            vec!["osc [\"0\", \"titre é\"] true"]
        );
        assert_eq!(
            parse_split(b"\x1b]8;;http://a/b;c\x1b\\x"),
            vec![
                "osc [\"8\", \"\", \"http://a/b\", \"c\"] false",
                "esc [] false \\",
                "print x"
            ]
        );
    }

    #[test]
    fn osc_is_bounded() {
        let mut seq = b"\x1b]2;".to_vec();
        seq.extend(core::iter::repeat_n(b'a', MAX_OSC_BYTES * 3));
        seq.push(0x07);
        let out = parse(&seq);
        assert_eq!(out.len(), 1);
        // « 2 » prend un octet (le « ; » n'est pas gardé), les « a » le reste.
        assert_eq!(
            out[0].len(),
            "osc [\"2\", \"\"] true".len() + MAX_OSC_BYTES - 1
        );
        let many = b"\x1b]1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18\x07";
        let out = parse(many);
        assert!(out[0].contains("\"16;17;18\""), "{out:?}");
    }

    #[test]
    fn dcs_is_hooked_passed_and_unhooked() {
        assert_eq!(
            parse_split(b"\x1bP1$qm\x1b\\"),
            vec![
                "hook [[1]] [36] false q",
                "put 6d",
                "unhook",
                "esc [] false \\"
            ]
        );
    }

    #[test]
    fn sos_pm_apc_are_swallowed() {
        assert_eq!(
            parse(b"\x1b_Gf=100;AAAA\x1b\\ok"),
            vec!["esc [] false \\", "print ok"]
        );
        assert_eq!(parse(b"\x1b^secret\x1b\\"), vec!["esc [] false \\"]);
    }
}
