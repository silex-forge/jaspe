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
//! valeurs telles quelles, sauf celle d'une fonction PCI, qu'elle nomme
//! d'après une courte table embarquée de classes et de fabricants,
//! l'identifiant brut restant montré (0.59.0).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

/// Lignes lues, au plus ; les suivantes sont ignorées.
pub const MAX_LINES: usize = 128;
/// Octets gardés d'un libellé ou d'une valeur, au plus.
pub const MAX_TEXT: usize = 96;
/// Caractères d'une rangée : au-delà, la ligne continue à la suivante (tient
/// dans la fenêtre « Matériel » à sa taille d'ouverture).
const WRAP: usize = 72;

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
        (Section::Memory, "usable") => "Utilisable",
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

/// Fabricants courants, par identifiant PCI. Une table courte, embarquée :
/// ce qui n'y est pas garde son identifiant, toujours montré.
/// Une partie de valeur (entre deux virgules) dite en français : les
/// tailles en Mo et Go comme dans le Moniteur, et les quelques mots que les
/// services disent en anglais.
fn french_part(part: &str) -> String {
    if let Some(name) = part.strip_prefix("driver ") {
        return format!("pilote {name}");
    }
    if let Some(class) = part.strip_prefix("class ") {
        return format!("classe {class}");
    }
    match part {
        "keyboard" => return String::from("clavier"),
        "mouse" => return String::from("souris"),
        _ => {}
    }
    if let Some((number, unit)) = part.split_once(' ') {
        let shift = match unit {
            "KiB" => Some(10),
            "MiB" => Some(20),
            "GiB" => Some(30),
            _ => None,
        };
        if let (Some(shift), Ok(n)) = (shift, number.parse::<u32>()) {
            return jaspe_charts::bytes(u64::from(n) << shift);
        }
    }
    String::from(part)
}

fn french(value: &str) -> String {
    value
        .split(", ")
        .map(french_part)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `text` en rangées d'au plus [`WRAP`] caractères, coupées aux espaces ;
/// les suivantes en retrait. Un mot plus long qu'une rangée reste entier
/// (la liste l'abrège).
fn wrapped(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut row = String::new();
    for word in text.split(' ') {
        let empty = row.trim_start().is_empty();
        let long = row.chars().count().saturating_add(word.chars().count()) >= WRAP;
        if !empty && long {
            out.push(core::mem::replace(&mut row, String::from("    ")));
            row.push_str(word);
        } else {
            if !empty {
                row.push(' ');
            }
            row.push_str(word);
        }
    }
    out.push(row);
    out
}

const VENDORS: [(u16, &str); 26] = [
    (0x1002, "AMD"),
    (0x1022, "AMD"),
    (0x104C, "Texas Instruments"),
    (0x10DE, "NVIDIA"),
    (0x10EC, "Realtek"),
    (0x1234, "QEMU"),
    (0x126F, "Silicon Motion"),
    (0x144D, "Samsung"),
    (0x14C3, "MediaTek"),
    (0x14E4, "Broadcom"),
    (0x15AD, "VMware"),
    (0x15B7, "Sandisk / WD"),
    (0x168C, "Qualcomm Atheros"),
    (0x17CB, "Qualcomm"),
    (0x1912, "Renesas"),
    (0x1987, "Phison"),
    (0x1AF4, "virtio"),
    (0x1B21, "ASMedia"),
    (0x1B36, "QEMU"),
    (0x1C5C, "SK hynix"),
    (0x1E0F, "Kioxia"),
    (0x8086, "Intel"),
    (0x8087, "Intel"),
    (0x80EE, "VirtualBox"),
    (0xC0A9, "Micron"),
    (0x1D0F, "Amazon"),
];

/// Classes PCI : classe de base, sous-classe et interface, `None` pour
/// « toutes ». La première ligne qui convient gagne : les plus précises
/// d'abord.
const CLASSES: [(u8, Option<u8>, Option<u8>, &str); 34] = [
    (0x01, Some(0x01), None, "Contrôleur IDE"),
    (0x01, Some(0x06), None, "Contrôleur SATA"),
    (0x01, Some(0x08), Some(0x02), "Stockage NVMe"),
    (0x01, None, None, "Stockage"),
    (0x02, Some(0x00), None, "Réseau Ethernet"),
    (0x02, None, None, "Réseau"),
    (0x03, None, None, "Graphique"),
    (0x04, Some(0x01), None, "Audio"),
    (0x04, Some(0x03), None, "Audio"),
    (0x04, None, None, "Multimédia"),
    (0x05, None, None, "Mémoire"),
    (0x06, Some(0x00), None, "Pont hôte"),
    (0x06, Some(0x01), None, "Pont ISA"),
    (0x06, Some(0x04), None, "Pont PCI"),
    (0x06, None, None, "Pont"),
    (0x07, None, None, "Communication"),
    (0x08, None, None, "Périphérique système"),
    (0x09, None, None, "Entrée"),
    (0x0C, Some(0x03), Some(0x00), "Contrôleur USB UHCI"),
    (0x0C, Some(0x03), Some(0x10), "Contrôleur USB OHCI"),
    (0x0C, Some(0x03), Some(0x20), "Contrôleur USB EHCI"),
    (0x0C, Some(0x03), Some(0x30), "Contrôleur USB xHCI"),
    (0x0C, Some(0x03), None, "Contrôleur USB"),
    (0x0C, Some(0x05), None, "SMBus"),
    (0x0C, None, None, "Bus série"),
    (0x0D, Some(0x11), None, "Bluetooth"),
    (0x0D, Some(0x20), None, "Wi-Fi"),
    (0x0D, Some(0x21), None, "Wi-Fi"),
    (0x0D, None, None, "Sans fil"),
    (0x0B, None, None, "Processeur"),
    (0x10, None, None, "Chiffrement"),
    (0x11, None, None, "Acquisition"),
    (0x12, None, None, "Accélérateur"),
    (0x0A, None, None, "Station d'accueil"),
];

/// Nombre hexadécimal d'exactement `digits` chiffres.
fn hex(text: &str, digits: usize) -> Option<u16> {
    (text.len() == digits && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u16::from_str_radix(text, 16).ok())
        .flatten()
}

/// Valeur d'une fonction PCI, lisible : `vvvv:dddd class bb.ss.ii [driver
/// nom]` devient « ce qu'elle est, qui l'a faite (identifiant brut), pilote ».
/// L'identifiant brut reste toujours ; une valeur d'une autre forme, ou
/// dont ni la classe ni le fabricant ne sont connus, est rendue telle
/// quelle.
pub(crate) fn pci_text(value: &str) -> String {
    named(value).unwrap_or_else(|| String::from(value))
}

fn named(value: &str) -> Option<String> {
    let mut words = value.split(' ');
    let id = words.next()?;
    let (vendor, device) = id.split_once(':')?;
    let vendor = hex(vendor, 4)?;
    hex(device, 4)?;
    if words.next()? != "class" {
        return None;
    }
    let class = words.next()?;
    let mut parts = class.split('.');
    let (base, sub, interface) = (
        u8::try_from(hex(parts.next()?, 2)?).ok()?,
        u8::try_from(hex(parts.next()?, 2)?).ok()?,
        u8::try_from(hex(parts.next()?, 2)?).ok()?,
    );
    if parts.next().is_some() {
        return None;
    }
    let driver = match (words.next(), words.next(), words.next()) {
        (None, _, _) => None,
        (Some("driver"), Some(name), None) if !name.is_empty() => Some(name),
        _ => return None,
    };
    let what = CLASSES
        .iter()
        .find(|c| c.0 == base && c.1.is_none_or(|s| s == sub) && c.2.is_none_or(|i| i == interface))
        .map(|c| c.3);
    let who = VENDORS.iter().find(|v| v.0 == vendor).map(|v| v.1);
    let mut text = match (what, who) {
        (Some(what), Some(who)) => format!("{what}, {who}"),
        (Some(one), None) | (None, Some(one)) => String::from(one),
        (None, None) => return None,
    };
    let _ = write!(text, " ({id}, classe {class})");
    if let Some(driver) = driver {
        let _ = write!(text, ", pilote {driver}");
    }
    Some(text)
}

/// Lit `source` : [`MAX_LINES`] lignes au plus, textes bornés.
pub(crate) fn lines(source: &mut dyn Inventory) -> Vec<Line> {
    let mut out = Vec::new();
    source.read(&mut |section, l, v| {
        if out.len() < MAX_LINES {
            out.push(Line {
                section,
                label: shown(label(section, l)),
                value: if section == Section::Pci {
                    shown(v)
                } else {
                    shown(&french(v))
                },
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
                if section == Section::Pci {
                    text.push_str(&pci_text(&line.value));
                } else {
                    text.push_str(&line.value);
                }
            }
            if line.label.is_empty() && line.value == "aucun" {
                text = String::from("Aucun");
            }
            rows.extend(wrapped(&text).into_iter().map(|t| (t, None)));
            empty = false;
        }
        if empty {
            rows.push((String::from("Non disponible"), None));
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

    fn texts(source: &mut Fixed) -> Vec<String> {
        rows(&lines(source)).into_iter().map(|r| r.0).collect()
    }

    /// Ce que la plateforme dit en anglais ou en unités binaires se lit en
    /// français, en Mo et Go comme dans le Moniteur.
    #[test]
    fn what_the_platform_says_in_english_is_shown_in_french() {
        let mut source = fixed(&[
            (Section::Memory, "total", "32197 MiB"),
            (Section::Memory, "usable", "512 MiB"),
            (
                Section::Storage,
                "00:04.0",
                "QEMU NVMe Ctrl, 64 MiB, driver quartz-nvmed",
            ),
            (
                Section::Usb,
                "1-1",
                "class 03.01.01, keyboard, driver quartz-xhci",
            ),
            (Section::Usb, "1-2", "class 03.01.02, mouse"),
        ]);
        let shown = texts(&mut source);
        for wanted in [
            "Totale : 33\u{a0}Go",
            "Utilisable : 536\u{a0}Mo",
            "00:04.0 : QEMU NVMe Ctrl, 67\u{a0}Mo, pilote quartz-nvmed",
            "1-1 : classe 03.01.01, clavier, pilote quartz-xhci",
            "1-2 : classe 03.01.02, souris",
        ] {
            assert!(shown.iter().any(|t| t == wanted), "{wanted} : {shown:?}");
        }
    }

    /// Une ligne sans nom qui dit « aucun » : le service est là et n'a rien
    /// trouvé ; « Non disponible » reste pour le service absent.
    #[test]
    fn nothing_found_is_not_the_same_as_no_service() {
        let shown = texts(&mut fixed(&[(Section::Usb, "", "aucun")]));
        let after = |title: &str| {
            let at = shown.iter().position(|t| t == title).unwrap();
            shown[at + 1].clone()
        };
        assert_eq!(after("Périphériques USB"), "Aucun");
        assert_eq!(after("Disques"), "Non disponible");
    }

    /// Une ligne longue continue à la rangée suivante au lieu d'être rognée :
    /// rien ne se perd.
    #[test]
    fn a_long_line_wraps_onto_indented_rows() {
        let tables = "RSDP XSDT FACP DSDT SSDT SSDT SSDT SSDT SSDT SSDT SSDT HPET APIC MCFG";
        let mut source = fixed(&[
            (
                Section::Pci,
                "00:14.0",
                "8086:777d class 0c.03.30 driver quartz-xhci",
            ),
            (Section::Acpi, "tables", tables),
        ]);
        let shown = texts(&mut source);
        assert!(shown.iter().all(|t| t.chars().count() <= WRAP), "{shown:?}");
        let joined = shown
            .iter()
            .map(|t| t.trim_start())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(joined.contains(
            "00:14.0 : Contrôleur USB xHCI, Intel (8086:777d, classe 0c.03.30), pilote quartz-xhci"
        ));
        assert!(joined.contains(&format!("Tables : {tables}")));
        assert!(shown.iter().filter(|t| t.starts_with("    ")).count() >= 2);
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
    /// celui de l'inventaire ; une section vide se dit « Non disponible ».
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
        assert_eq!(text.get(4), Some(&"Non disponible"));
        let pci = text.iter().position(|t| *t == "Périphériques PCI").unwrap();
        assert_eq!(
            text.get(pci + 1..pci + 4).unwrap(),
            ["00:1f.0 : 8086:a0a4", "00:02.0", "Périphériques USB"]
        );
        // Neuf titres, quatre lignes, sept sections vides.
        assert_eq!(all.len(), 9 + 4 + 7);
        assert_eq!(rows(&[]).len(), 18);
    }

    /// Une fonction PCI se lit : ce qu'elle est (la classe la plus précise
    /// connue), qui l'a faite, puis l'identifiant brut, toujours montré ;
    /// le pilote suit quand Quartz en nomme un. Ce qui n'a pas la forme
    /// attendue est montré tel quel.
    #[test]
    fn pci_functions_are_named() {
        for (raw, named) in [
            (
                "144d:a80c class 01.08.02 driver quartz-nvme",
                "Stockage NVMe, Samsung (144d:a80c, classe 01.08.02), pilote quartz-nvme",
            ),
            (
                "1022:15b9 class 0c.03.30 driver quartz-xhci",
                "Contrôleur USB xHCI, AMD (1022:15b9, classe 0c.03.30), pilote quartz-xhci",
            ),
            (
                "14c3:0616 class 02.80.00",
                "Réseau, MediaTek (14c3:0616, classe 02.80.00)",
            ),
            (
                "1002:15bf class 03.00.00",
                "Graphique, AMD (1002:15bf, classe 03.00.00)",
            ),
            (
                "8086:a0a4 class 06.01.00",
                "Pont ISA, Intel (8086:a0a4, classe 06.01.00)",
            ),
            (
                "10ec:8168 class 02.00.00",
                "Réseau Ethernet, Realtek (10ec:8168, classe 02.00.00)",
            ),
            (
                "15b7:5006 class 01.08.02",
                "Stockage NVMe, Sandisk / WD (15b7:5006, classe 01.08.02)",
            ),
            (
                "1af4:1050 class 03.80.00",
                "Graphique, virtio (1af4:1050, classe 03.80.00)",
            ),
            (
                "1b36:000d class 0c.03.30",
                "Contrôleur USB xHCI, QEMU (1b36:000d, classe 0c.03.30)",
            ),
            // Sous-classe inconnue : la classe de base ; classe inconnue :
            // le fabricant seul ; fabricant inconnu : la classe seule.
            (
                "8086:1234 class 01.77.00",
                "Stockage, Intel (8086:1234, classe 01.77.00)",
            ),
            (
                "8086:1234 class e0.00.00",
                "Intel (8086:1234, classe e0.00.00)",
            ),
            (
                "abcd:0001 class 03.00.00",
                "Graphique (abcd:0001, classe 03.00.00)",
            ),
            ("abcd:0001 class e0.00.00", "abcd:0001 class e0.00.00"),
            // Hors du format : tel quel.
            ("8086:a0a4", "8086:a0a4"),
            ("", ""),
            ("zz:1 class 03", "zz:1 class 03"),
            ("8086:a0 class 03.00.00", "8086:a0 class 03.00.00"),
            ("8086:a0a4 class 3.00.00", "8086:a0a4 class 3.00.00"),
            ("8086:a0a4 class 03.00.00.00", "8086:a0a4 class 03.00.00.00"),
            (
                "8086:a0a4 class 03.00.00 pilote x",
                "8086:a0a4 class 03.00.00 pilote x",
            ),
            (
                "8086:a0a4 class 0c.03.40",
                "Contrôleur USB, Intel (8086:a0a4, classe 0c.03.40)",
            ),
            (
                "8086:a0a4 class 03.00.00 extra",
                "8086:a0a4 class 03.00.00 extra",
            ),
        ] {
            assert_eq!(pci_text(raw), named, "{raw}");
        }
        // À l'affichage, seules les lignes de la section PCI sont nommées.
        let mut source = fixed(&[
            (Section::Pci, "01:00.0", "144d:a80c class 01.08.02"),
            (Section::Usb, "1", "144d:a80c class 01.08.02"),
        ]);
        let all = rows(&lines(&mut source));
        let text: Vec<&str> = all.iter().map(|r| r.0.as_str()).collect();
        assert!(text.contains(&"01:00.0 : Stockage NVMe, Samsung (144d:a80c, classe 01.08.02)"));
        assert!(text.contains(&"1 : 144d:a80c class 01.08.02"));
    }
}
