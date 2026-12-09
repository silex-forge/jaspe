//! Dérivation des dessins IconPark avant l'encodage de l'atlas (charte,
//! § 5.2), partagée par `build.rs` et par les tests :
//!
//! 1. retouches déclarées dans `design/outils/retouches.toml` (remplir ou
//!    tracer un élément existant d'un autre emplacement, ajouter un
//!    élément) ;
//! 2. règle du cœur : si le dessin n'a toujours pas d'emplacement D, une
//!    plaque rectangulaire D sous chaque groupe de traits intérieurs C
//!    (éléments à moins de 6 unités les uns des autres), débordant de
//!    4 unités autour du groupe, tenue à 3 unités du bord du corps B qui la
//!    contient ; une plaque de moins de 36 unités² est abandonnée.
//!
//! Les SVG d'IconPark recopiés sont plats (un élément de forme par ligne,
//! ni groupe ni transformation) : on les lit élément par élément, on les
//! modifie, et on réécrit un SVG que `jaspe-svg-subset` analyse ensuite.
//! Ce code ne tourne qu'à la construction, sur des fichiers du dépôt ;
//! il renvoie des erreurs explicites plutôt que de paniquer.

use std::fmt::Write as _;

/// Débord de la plaque autour des traits intérieurs (un trait, 4 unités).
pub const PLATE_MARGIN: f64 = 4.0;
/// Retrait de la plaque par rapport au bord du corps (demi-trait + 1).
pub const BODY_INSET: f64 = 3.0;
/// Aire minimale d'une plaque (6 × 6 unités), sinon elle ne se verrait pas.
pub const MIN_PLATE_AREA: f64 = 36.0;
/// Distance sous laquelle deux traits intérieurs forment un même groupe.
pub const GROUP_GAP: f64 = 6.0;

/// Balises de forme d'IconPark.
const SHAPES: &[&str] = &[
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

/// Emplacements de couleur et leur couleur réservée dans IconPark.
const SLOTS: &[(char, &str)] = &[
    ('A', "black"),
    ('B', "#2F88FF"),
    ('C', "white"),
    ('D', "#43CCF8"),
];

/// Élément de forme : balise et attributs, dans l'ordre du fichier.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Balise (`path`, `rect`…).
    pub tag: String,
    /// Attributs (nom, valeur), sans échappement.
    pub attrs: Vec<(String, String)>,
}

impl Element {
    fn get(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, name: &str, value: &str) {
        if let Some(a) = self.attrs.iter_mut().find(|(n, _)| n == name) {
            a.1 = value.to_string();
        } else {
            self.attrs.push((name.to_string(), value.to_string()));
        }
    }

    /// Emplacement d'une peinture (`fill` ou `stroke`), `None` si absente.
    fn slot(&self, paint: &str) -> Option<char> {
        let v = self.get(paint)?.to_ascii_lowercase();
        SLOTS
            .iter()
            .find(|(_, c)| c.to_ascii_lowercase() == v || (*c == "black" && v == "#000"))
            .map(|(s, _)| *s)
    }
}

/// Couleur réservée d'un emplacement.
fn color(slot: char) -> Result<&'static str, String> {
    SLOTS
        .iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, c)| *c)
        .ok_or_else(|| format!("emplacement inconnu : {slot}"))
}

/// Dessin découpé : la balise `<svg …>` d'ouverture et les éléments.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// Balise d'ouverture, telle quelle.
    pub head: String,
    /// Éléments de forme, dans l'ordre.
    pub elements: Vec<Element>,
}

fn attributes(mut s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Ok(out);
        }
        let eq = s
            .find('=')
            .ok_or_else(|| format!("attribut sans valeur : {s}"))?;
        let name = s[..eq].trim().to_string();
        let rest = s[eq + 1..].trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'');
        let q = q.ok_or_else(|| format!("valeur sans guillemets : {rest}"))?;
        let end = rest[1..]
            .find(q)
            .ok_or_else(|| format!("guillemet non fermé : {rest}"))?;
        out.push((name, rest[1..=end].to_string()));
        s = &rest[end + 2..];
    }
}

impl Drawing {
    /// Découpe un SVG plat d'IconPark.
    pub fn parse(svg: &str) -> Result<Self, String> {
        let start = svg.find("<svg").ok_or("pas de balise <svg>")?;
        let head_end = start + svg[start..].find('>').ok_or("balise <svg> non fermée")?;
        let head = svg[start..=head_end].to_string();
        let mut rest = &svg[head_end + 1..];
        let mut elements = Vec::new();
        loop {
            let open = rest.find('<').ok_or("pas de </svg>")?;
            rest = &rest[open..];
            if rest.starts_with("</svg>") {
                break;
            }
            let close = rest.find("/>").ok_or("élément non auto-fermé")?;
            let body = &rest[1..close];
            let (tag, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            if !SHAPES.contains(&tag) {
                return Err(format!("élément inattendu : <{tag}>"));
            }
            elements.push(Element {
                tag: tag.to_string(),
                attrs: attributes(attrs)?,
            });
            rest = &rest[close + 2..];
        }
        Ok(Self { head, elements })
    }

    /// Réécrit le SVG.
    #[must_use]
    pub fn to_svg(&self) -> String {
        let mut s = self.head.clone();
        s.push('\n');
        for e in &self.elements {
            s.push('<');
            s.push_str(&e.tag);
            for (n, v) in &e.attrs {
                let _ = write!(s, " {n}=\"{v}\"");
            }
            s.push_str("/>\n");
        }
        s.push_str("</svg>\n");
        s
    }

    /// Emplacements employés, triés (`"ABC"`).
    #[must_use]
    pub fn slots(&self) -> String {
        let mut v: Vec<char> = self
            .elements
            .iter()
            .flat_map(|e| [e.slot("fill"), e.slot("stroke")])
            .flatten()
            .collect();
        v.sort_unstable();
        v.dedup();
        v.into_iter().collect()
    }
}

// ------------------------------------------------------------- retouches

/// Retouches d'une icône.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retouch {
    /// (indice, emplacement) : remplissage d'un élément existant.
    pub fill: Vec<(usize, char)>,
    /// (indice, emplacement) : trait d'un élément existant.
    pub stroke: Vec<(usize, char)>,
    /// (avant, élément) : élément nouveau, inséré avant l'indice d'origine.
    pub add: Vec<(usize, Element)>,
}

/// Valeur du sous-ensemble de TOML lu ici.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Int(i64),
    Table(Vec<(String, Value)>),
    Array(Vec<Value>),
}

/// Document lu : (chemin de la table, paires clé = valeur), dans l'ordre.
type Document = Vec<(Vec<String>, Vec<(String, Value)>)>;

struct Toml<'a> {
    s: &'a [u8],
    i: usize,
}

impl Toml<'_> {
    /// Saute blancs, fins de ligne et commentaires.
    fn skip(&mut self) {
        while let Some(&c) = self.s.get(self.i) {
            if c == b'#' {
                while self.s.get(self.i).is_some_and(|&c| c != b'\n') {
                    self.i += 1;
                }
            } else if c.is_ascii_whitespace() {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.s.get(self.i).copied()
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("« {} » attendu à l'octet {}", c as char, self.i))
        }
    }

    fn key(&mut self) -> Result<String, String> {
        if self.peek() == Some(b'"') {
            return self.string();
        }
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
        {
            self.i += 1;
        }
        if start == self.i {
            return Err(format!("clé attendue à l'octet {start}"));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.i]).into_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let start = self.i;
        while self.s.get(self.i).is_some_and(|&c| c != b'"' && c != b'\n') {
            self.i += 1;
        }
        if self.s.get(self.i) != Some(&b'"') {
            return Err(format!("chaîne non fermée à l'octet {start}"));
        }
        let v = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
        self.i += 1;
        Ok(v)
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.peek() {
            Some(b'"') => self.string().map(Value::Str),
            Some(b'{') => {
                self.i += 1;
                let mut t = Vec::new();
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(Value::Table(t));
                }
                loop {
                    let k = self.key()?;
                    self.expect(b'=')?;
                    t.push((k, self.value()?));
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Value::Table(t));
                        }
                        _ => return Err(format!("« , » ou « }} » attendu à l'octet {}", self.i)),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    if self.peek() == Some(b']') {
                        self.i += 1;
                        return Ok(Value::Array(a));
                    }
                    a.push(self.value()?);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {}
                        _ => return Err(format!("« , » ou « ] » attendu à l'octet {}", self.i)),
                    }
                }
            }
            Some(c) if c.is_ascii_digit() || c == b'-' => {
                let start = self.i;
                self.i += 1;
                while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
                let t = String::from_utf8_lossy(&self.s[start..self.i]);
                t.parse()
                    .map(Value::Int)
                    .map_err(|_| format!("entier invalide : {t}"))
            }
            _ => Err(format!("valeur attendue à l'octet {}", self.i)),
        }
    }

    /// Document : en-têtes `[a."b"]` et paires `clé = valeur`.
    fn document(&mut self) -> Result<Document, String> {
        let mut doc: Document = vec![(Vec::new(), Vec::new())];
        while let Some(c) = self.peek() {
            if c == b'[' {
                self.i += 1;
                let mut path = vec![self.key()?];
                while self.peek() == Some(b'.') {
                    self.i += 1;
                    path.push(self.key()?);
                }
                self.expect(b']')?;
                doc.push((path, Vec::new()));
            } else {
                let k = self.key()?;
                self.expect(b'=')?;
                let v = self.value()?;
                doc.last_mut().ok_or("document vide")?.1.push((k, v));
            }
        }
        Ok(doc)
    }
}

fn slot_of(v: &Value) -> Result<char, String> {
    match v {
        Value::Str(s) if s.len() == 1 && color(s.chars().next().unwrap_or(' ')).is_ok() => {
            Ok(s.chars().next().unwrap_or(' '))
        }
        _ => Err(format!("emplacement attendu (A, B, C ou D) : {v:?}")),
    }
}

fn index_map(v: &Value) -> Result<Vec<(usize, char)>, String> {
    let Value::Table(t) = v else {
        return Err(format!("table d'indices attendue : {v:?}"));
    };
    t.iter()
        .map(|(k, v)| {
            let i = k.parse().map_err(|_| format!("indice invalide : {k}"))?;
            Ok((i, slot_of(v)?))
        })
        .collect()
}

fn addition(v: &Value) -> Result<(usize, Element), String> {
    let Value::Table(t) = v else {
        return Err(format!("ajout attendu : {v:?}"));
    };
    let mut before = None;
    let mut tag = None;
    let mut attrs = Vec::new();
    let mut stroked = false;
    for (k, v) in t {
        match (k.as_str(), v) {
            ("avant", Value::Int(i)) => {
                before = Some(usize::try_from(*i).map_err(|_| format!("indice négatif : {i}"))?);
            }
            ("balise", Value::Str(s)) if SHAPES.contains(&s.as_str()) => tag = Some(s.clone()),
            ("fill" | "stroke", v) => {
                stroked |= k == "stroke";
                attrs.push((k.clone(), color(slot_of(v)?)?.to_string()));
            }
            (_, Value::Str(s)) => attrs.push((k.clone(), s.clone())),
            (_, Value::Int(i)) => attrs.push((k.clone(), i.to_string())),
            _ => return Err(format!("attribut d'ajout inattendu : {k}")),
        }
    }
    if stroked {
        // Trait de 4 unités, bouts et angles ronds, comme IconPark.
        for (n, v) in [
            ("stroke-width", "4"),
            ("stroke-linecap", "round"),
            ("stroke-linejoin", "round"),
        ] {
            attrs.push((n.to_string(), v.to_string()));
        }
    }
    let tag = tag.ok_or("ajout sans balise de forme")?;
    Ok((
        before.ok_or("ajout sans « avant »")?,
        Element { tag, attrs },
    ))
}

/// Lit `retouches.toml` : (« Catégorie/nom », retouches).
pub fn parse_retouches(text: &str) -> Result<Vec<(String, Retouch)>, String> {
    let doc = Toml {
        s: text.as_bytes(),
        i: 0,
    }
    .document()?;
    let mut out = Vec::new();
    for (path, pairs) in doc {
        match path.as_slice() {
            [] if pairs.is_empty() => continue,
            [t, name] if t == "icone" => {
                let mut r = Retouch::default();
                for (k, v) in &pairs {
                    match (k.as_str(), v) {
                        ("remplir", v) => r.fill = index_map(v)?,
                        ("tracer", v) => r.stroke = index_map(v)?,
                        ("ajouter", Value::Array(a)) => {
                            r.add = a.iter().map(addition).collect::<Result<_, _>>()?;
                        }
                        _ => return Err(format!("{name} : clé inattendue {k}")),
                    }
                }
                if out.iter().any(|(n, _)| n == name) {
                    return Err(format!("{name} retouchée deux fois"));
                }
                out.push((name.clone(), r));
            }
            _ => return Err(format!("table inattendue : {path:?}")),
        }
    }
    Ok(out)
}

/// Applique des retouches ; les indices sont ceux du dessin d'origine.
pub fn retouch(d: &Drawing, r: &Retouch) -> Result<Drawing, String> {
    let mut out = d.clone();
    let n = d.elements.len();
    for (paint, list) in [("fill", &r.fill), ("stroke", &r.stroke)] {
        for &(i, slot) in list {
            let e = out
                .elements
                .get_mut(i)
                .ok_or_else(|| format!("indice {i} hors du dessin ({n} éléments)"))?;
            e.set(paint, color(slot)?);
        }
    }
    // Insertions de la plus lointaine à la plus proche : les indices
    // d'origine restent valables ; à indice égal, l'ordre déclaré est gardé.
    let mut adds: Vec<&(usize, Element)> = r.add.iter().collect();
    adds.sort_by_key(|(before, _)| std::cmp::Reverse(*before));
    let mut k = 0;
    while k < adds.len() {
        let before = adds[k].0;
        if before > n {
            return Err(format!(
                "ajout avant {before}, hors du dessin ({n} éléments)"
            ));
        }
        let mut j = k;
        while j < adds.len() && adds[j].0 == before {
            j += 1;
        }
        let group: Vec<Element> = adds[k..j].iter().map(|(_, e)| e.clone()).collect();
        out.elements.splice(before..before, group);
        k = j;
    }
    Ok(out)
}

// -------------------------------------------------------- règle du cœur

/// Boîte englobante (x0, y0, x1, y1), en unités.
pub type Bounds = (f64, f64, f64, f64);

fn overlaps(a: Bounds, b: Bounds, gap: f64) -> bool {
    a.0 <= b.2 + gap && b.0 <= a.2 + gap && a.1 <= b.3 + gap && b.1 <= a.3 + gap
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn area(b: Bounds) -> f64 {
    (b.2 - b.0) * (b.3 - b.1)
}

/// Règle du cœur. `bounds` donne la boîte de la géométrie d'un élément
/// (sans l'épaisseur du trait), `None` s'il n'en a pas.
pub fn heart_rule(
    d: &Drawing,
    bounds: impl Fn(&Element) -> Option<Bounds>,
) -> Result<Drawing, String> {
    if d.slots().contains('D') {
        return Ok(d.clone());
    }
    let mut groups: Vec<(usize, Bounds)> = Vec::new();
    for (i, e) in d.elements.iter().enumerate() {
        if e.slot("fill") != Some('C') && e.slot("stroke") != Some('C') {
            continue;
        }
        let Some(b) = bounds(e) else { continue };
        if let Some(g) = groups.iter_mut().find(|g| overlaps(b, g.1, GROUP_GAP)) {
            g.1 = union(g.1, b);
        } else {
            groups.push((i, b));
        }
    }
    let bodies: Vec<Bounds> = d
        .elements
        .iter()
        .filter(|e| e.slot("fill") == Some('B'))
        .filter_map(&bounds)
        .collect();
    let mut plates: Vec<(usize, Element)> = Vec::new();
    for (first, g) in groups {
        let (cx, cy) = ((g.0 + g.2) / 2.0, (g.1 + g.3) / 2.0);
        let host = bodies
            .iter()
            .filter(|h| h.0 <= cx && cx <= h.2 && h.1 <= cy && cy <= h.3)
            .min_by(|a, b| area(**a).total_cmp(&area(**b)));
        let Some(h) = host else { continue };
        let p = (
            (g.0 - PLATE_MARGIN).max(h.0 + BODY_INSET),
            (g.1 - PLATE_MARGIN).max(h.1 + BODY_INSET),
            (g.2 + PLATE_MARGIN).min(h.2 - BODY_INSET),
            (g.3 + PLATE_MARGIN).min(h.3 - BODY_INSET),
        );
        if p.2 <= p.0 || p.3 <= p.1 || area(p) < MIN_PLATE_AREA {
            continue;
        }
        let attrs = [
            ("x", p.0),
            ("y", p.1),
            ("width", p.2 - p.0),
            ("height", p.3 - p.1),
        ]
        .iter()
        .map(|(n, v)| ((*n).to_string(), format!("{v}")))
        .chain([("fill".to_string(), color('D')?.to_string())])
        .collect();
        plates.push((
            first,
            Element {
                tag: "rect".to_string(),
                attrs,
            },
        ));
    }
    retouch(
        d,
        &Retouch {
            add: plates,
            ..Retouch::default()
        },
    )
}

/// Boîte de la géométrie d'un élément, lue par `jaspe-svg-subset` (courbes
/// aplaties, sans l'épaisseur du trait).
#[must_use]
pub fn subset_bounds(head: &str, e: &Element) -> Option<Bounds> {
    let mut shape = e.clone();
    shape.attrs.retain(|(n, _)| {
        !(n == "fill" || n.starts_with("stroke") || n == "clip-rule" || n == "fill-rule")
    });
    shape.set("fill", "black");
    let svg = Drawing {
        head: head.to_string(),
        elements: vec![shape],
    }
    .to_svg();
    let icon = jaspe_svg_subset::parse(svg.as_bytes()).ok()?;
    let mut b: Option<Bounds> = None;
    for v in icon
        .layers
        .iter()
        .flat_map(|l| &l.contours)
        .flat_map(|c| &c.vertices)
    {
        let (x, y) = (
            f64::from(v.point.x.raw()) / 256.0,
            f64::from(v.point.y.raw()) / 256.0,
        );
        b = Some(b.map_or((x, y, x, y), |b| union(b, (x, y, x, y))));
    }
    b
}

/// Dérivation complète d'un dessin : retouches éventuelles, puis règle du
/// cœur.
pub fn derive(svg: &str, retouches: Option<&Retouch>) -> Result<Drawing, String> {
    let d = Drawing::parse(svg)?;
    let d = match retouches {
        Some(r) => retouch(&d, r)?,
        None => d,
    };
    let head = d.head.clone();
    heart_rule(&d, |e| subset_bounds(&head, e))
}
