//! Ce que l'application « Matériel » demande à un inventaire de la
//! machine.
//!
//! Le bureau ne sonde rien : la plateforme lui donne un [`Inventory`] (le
//! service d'inventaire de Quartz, complété par ce que l'assembleur sait de
//! l'écran, de la mémoire et des entrées ; [`crate::fake::SampleInventory`]
//! sur l'hôte).
//!
//! **Format.** Des lignes, chacune d'une [`Section`], faites d'un libellé
//! et d'une valeur : du texte, [`MAX_TEXT`] octets au plus chacun,
//! [`MAX_LINES`] lignes au plus. Les numéros des sections 1 à 8 et les
//! libellés `vendor`, `brand`, `threads` (processeur), `mode` (écran) et
//! `tables` (ACPI) sont ceux du protocole d'inventaire de Quartz : son
//! client se branche sans table de correspondance. L'application traduit
//! les titres et les libellés qu'elle connaît — ceux-là, et `total`
//! (mémoire), `scale` (écran), `keyboard` et `pointer` (entrées), `vendor`
//! et `version` (micrologiciel) —, montre les autres tels quels, et les
//! valeurs toujours telles quelles.

use alloc::string::String;
use alloc::vec::Vec;

/// Lignes lues, au plus ; les suivantes sont ignorées.
pub const MAX_LINES: usize = 128;
/// Octets gardés d'un libellé ou d'une valeur, au plus.
pub const MAX_TEXT: usize = 96;

/// Chapitre de l'inventaire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    /// Processeur : fabricant, modèle, processeurs logiques.
    Processor,
    /// Mémoire vive.
    Memory,
    /// Écran et mode d'affichage.
    Screen,
    /// Périphériques PCI : adresse, fabricant, modèle, classe.
    Pci,
    /// Tables ACPI.
    Acpi,
    /// Périphériques USB.
    Usb,
    /// Disques.
    Storage,
    /// Clavier et pointeur.
    Input,
    /// Micrologiciel.
    Firmware,
}

impl Section {
    /// Toutes, dans l'ordre de l'affichage.
    pub const ALL: [Self; 9] = [
        Self::Processor,
        Self::Memory,
        Self::Screen,
        Self::Storage,
        Self::Input,
        Self::Pci,
        Self::Usb,
        Self::Firmware,
        Self::Acpi,
    ];

    /// Numéro de la section sur le fil (1 à 8 : ceux de Quartz).
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::Processor => 1,
            Self::Memory => 2,
            Self::Screen => 3,
            Self::Pci => 4,
            Self::Acpi => 5,
            Self::Usb => 6,
            Self::Storage => 7,
            Self::Input => 8,
            Self::Firmware => 9,
        }
    }

    /// Section de numéro `number`.
    #[must_use]
    pub const fn from_number(number: u8) -> Option<Self> {
        Some(match number {
            1 => Self::Processor,
            2 => Self::Memory,
            3 => Self::Screen,
            4 => Self::Pci,
            5 => Self::Acpi,
            6 => Self::Usb,
            7 => Self::Storage,
            8 => Self::Input,
            9 => Self::Firmware,
            _ => return None,
        })
    }

    /// Titre montré.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Processor => "Processeur",
            Self::Memory => "Mémoire",
            Self::Screen => "Écran",
            Self::Pci => "Périphériques PCI",
            Self::Acpi => "ACPI",
            Self::Usb => "Périphériques USB",
            Self::Storage => "Disques",
            Self::Input => "Clavier et pointeur",
            Self::Firmware => "Micrologiciel",
        }
    }

    /// Icône de l'atlas qui marque le titre.
    pub(crate) const fn icon(self) -> &'static str {
        match self {
            Self::Processor => "cpu",
            Self::Memory => "memory",
            Self::Screen => "computer",
            Self::Pci => "network-tree",
            Self::Acpi => "file-cabinet",
            Self::Usb => "transfer-data",
            Self::Storage => "hard-disk",
            Self::Input => "adjustment",
            Self::Firmware => "setting-two",
        }
    }
}

/// Un inventaire de la machine. L'appel est borné : il rend la main sans
/// attendre l'utilisateur.
pub trait Inventory {
    /// Appelle `line(section, libellé, valeur)` pour chaque ligne connue,
    /// dans l'ordre de l'inventaire. Une section sans ligne n'est pas
    /// annoncée : l'application la montre vide.
    fn read(&mut self, line: &mut dyn FnMut(Section, &str, &str));
}

/// Une ligne gardée par l'application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub section: Section,
    pub label: String,
    pub value: String,
}

/// `text` tel qu'il sera montré : [`MAX_TEXT`] octets au plus, coupé entre
/// deux caractères, les caractères de contrôle remplacés par une espace.
fn shown(text: &str) -> String {
    let end = text.floor_char_boundary(MAX_TEXT);
    text.get(..end)
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Libellé traduit quand il est connu, tel quel sinon.
fn label(section: Section, label: &str) -> &str {
    match (section, label) {
        (Section::Processor, "vendor") => "Fabricant",
        (Section::Processor, "brand") => "Modèle",
        (Section::Processor, "threads") => "Processeurs logiques",
        (Section::Memory, "total") => "Totale",
        (Section::Screen, "mode") => "Mode",
        (Section::Screen, "scale") => "Échelle",
        (Section::Input, "keyboard") => "Clavier",
        (Section::Input, "pointer") => "Pointeur",
        (Section::Firmware, "vendor") => "Éditeur",
        (Section::Firmware, "version") => "Version",
        (Section::Acpi, "tables") => "Tables",
        _ => label,
    }
}

/// Lit `source` : [`MAX_LINES`] lignes au plus, textes bornés.
pub(crate) fn lines(source: &mut dyn Inventory) -> Vec<Line> {
    let mut out = Vec::new();
    source.read(&mut |section, l, v| {
        if out.len() < MAX_LINES {
            out.push(Line {
                section,
                label: shown(label(section, l)),
                value: shown(v),
            });
        }
    });
    out
}

/// Rangées de l'application : pour chaque section, dans l'ordre de
/// [`Section::ALL`], son titre (avec la section, pour l'icône) puis ses
/// lignes « libellé : valeur », ou un tiret quand elle est vide.
pub(crate) fn rows(lines: &[Line]) -> Vec<(String, Option<Section>)> {
    let mut rows = Vec::new();
    for section in Section::ALL {
        rows.push((String::from(section.title()), Some(section)));
        let mut empty = true;
        for line in lines.iter().filter(|l| l.section == section) {
            let mut text = line.label.clone();
            if !line.value.is_empty() {
                if !text.is_empty() {
                    text.push_str(" : ");
                }
                text.push_str(&line.value);
            }
            rows.push((text, None));
            empty = false;
        }
        if empty {
            rows.push((String::from("—"), None));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::format;

    struct Fixed(Vec<(Section, String, String)>);

    impl Inventory for Fixed {
        fn read(&mut self, line: &mut dyn FnMut(Section, &str, &str)) {
            for (s, l, v) in &self.0 {
                line(*s, l, v);
            }
        }
    }

    fn fixed(lines: &[(Section, &str, &str)]) -> Fixed {
        Fixed(
            lines
                .iter()
                .map(|(s, l, v)| (*s, String::from(*l), String::from(*v)))
                .collect(),
        )
    }

    /// Les numéros 1 à 8 sont ceux du protocole de Quartz ; chaque section
    /// a le sien, un titre, et paraît une fois.
    #[test]
    fn the_sections_keep_the_numbers_of_the_wire() {
        let wire = [
            Section::Processor,
            Section::Memory,
            Section::Screen,
            Section::Pci,
            Section::Acpi,
            Section::Usb,
            Section::Storage,
            Section::Input,
            Section::Firmware,
        ];
        for (i, section) in wire.iter().enumerate() {
            let number = u8::try_from(i).unwrap() + 1;
            assert_eq!(section.number(), number);
            assert_eq!(Section::from_number(number), Some(*section));
            assert!(!section.title().is_empty() && !section.icon().is_empty());
            assert_eq!(Section::ALL.iter().filter(|s| *s == section).count(), 1);
        }
        assert_eq!(Section::from_number(0), None);
        assert_eq!(Section::from_number(10), None);
        assert_eq!(Section::ALL.len(), wire.len());
    }

    /// Ce que l'inventaire rend est borné avant d'être gardé : nombre de
    /// lignes, octets d'un texte, caractères de contrôle.
    #[test]
    fn what_the_inventory_says_is_bounded() {
        let long = "é".repeat(MAX_TEXT);
        let mut source = fixed(&[
            (Section::Pci, "00:02.0", "8086:9a49 class 03.00.00"),
            (Section::Pci, &long, &long),
            (Section::Usb, "a\tb\u{7}", "c\nd"),
        ]);
        let got = lines(&mut source);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].value, "8086:9a49 class 03.00.00");
        // Coupé entre deux caractères, jamais au milieu.
        assert_eq!(got[1].label.len(), MAX_TEXT);
        assert_eq!(got[1].label, "é".repeat(MAX_TEXT / 2));
        assert_eq!(got[1].value, got[1].label);
        assert_eq!(
            (got[2].label.as_str(), got[2].value.as_str()),
            ("a b ", "c d")
        );
        let many: Vec<(Section, String, String)> = (0..MAX_LINES + 5)
            .map(|i| (Section::Pci, format!("{i}"), String::new()))
            .collect();
        let got = lines(&mut Fixed(many));
        assert_eq!(got.len(), MAX_LINES);
        assert_eq!(got.last().unwrap().label, format!("{}", MAX_LINES - 1));
    }

    /// Les libellés connus sont traduits dans leur section seulement ; les
    /// autres passent tels quels, les valeurs toujours.
    #[test]
    fn known_labels_are_translated_in_their_own_section() {
        let mut source = fixed(&[
            (Section::Processor, "vendor", "vendor"),
            (Section::Processor, "brand", "x"),
            (Section::Processor, "threads", "16"),
            (Section::Firmware, "vendor", "y"),
            (Section::Screen, "mode", "800x600 bgrx"),
            (Section::Pci, "mode", "z"),
            (Section::Acpi, "tables", "FACP APIC"),
            (Section::Memory, "total", "16 Gio"),
            (Section::Input, "keyboard", "PS/2"),
        ]);
        let got: Vec<(String, String)> = lines(&mut source)
            .into_iter()
            .map(|l| (l.label, l.value))
            .collect();
        let want = [
            ("Fabricant", "vendor"),
            ("Modèle", "x"),
            ("Processeurs logiques", "16"),
            ("Éditeur", "y"),
            ("Mode", "800x600 bgrx"),
            ("mode", "z"),
            ("Tables", "FACP APIC"),
            ("Totale", "16 Gio"),
            ("Clavier", "PS/2"),
        ];
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert_eq!((g.0.as_str(), g.1.as_str()), w);
        }
    }

    /// Toutes les sections paraissent, dans l'ordre de l'affichage et non
    /// celui de l'inventaire ; une section vide montre un tiret.
    #[test]
    fn every_section_is_shown_even_empty() {
        let mut source = fixed(&[
            (Section::Pci, "00:1f.0", "8086:a0a4"),
            (Section::Processor, "threads", "8"),
            (Section::Pci, "00:02.0", ""),
            (Section::Processor, "", "sans libellé"),
        ]);
        let all = rows(&lines(&mut source));
        let titles: Vec<Section> = all.iter().filter_map(|r| r.1).collect();
        assert_eq!(titles, Section::ALL);
        let text: Vec<&str> = all.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            text.get(..4).unwrap(),
            [
                "Processeur",
                "Processeurs logiques : 8",
                "sans libellé",
                "Mémoire"
            ]
        );
        assert_eq!(text.get(4), Some(&"—"));
        let pci = text.iter().position(|t| *t == "Périphériques PCI").unwrap();
        assert_eq!(
            text.get(pci + 1..pci + 4).unwrap(),
            ["00:1f.0 : 8086:a0a4", "00:02.0", "Périphériques USB"]
        );
        // Neuf titres, quatre lignes, sept sections vides.
        assert_eq!(all.len(), 9 + 4 + 7);
        assert_eq!(rows(&[]).len(), 18);
    }
}
