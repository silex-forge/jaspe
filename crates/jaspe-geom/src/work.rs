//! Budget de travail d'un appel, partagé par toutes les crates de Jaspe.
//!
//! La mise en forme, la mise en page et le cœur d'interface comptent leurs
//! pas dans un [`Work`] : chaque tour des boucles dont la longueur dépend
//! de l'entrée (texte, police, arbre) dépense au moins un pas. Une fonction
//! sans budget prend [`Work::for_text`] et rend, s'il s'épuise, un résultat
//! dégradé mais cohérent ; sa variante à budget le dit par [`Exhausted`].
//! Ici (et non dans `jaspe-text`) pour que le profil de démarrage, sans
//! moteur de polices, compte son travail de la même façon.

/// Compteur de pas, plafonné.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    spent: u64,
    limit: u64,
    exhausted: bool,
}

/// Budget épuisé : pas dépensés et plafond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exhausted {
    /// Pas dépensés.
    pub spent: u64,
    /// Plafond.
    pub limit: u64,
}

impl core::fmt::Display for Exhausted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "budget de travail épuisé ({} pas sur {})",
            self.spent, self.limit
        )
    }
}

impl Work {
    /// Pas permis par octet de texte dans [`Work::for_text`].
    pub const PER_BYTE: u64 = 256;
    /// Pas permis quelle que soit la longueur du texte.
    pub const BASE: u64 = 1 << 16;

    /// Budget de `limit` pas.
    #[must_use]
    pub const fn new(limit: u64) -> Self {
        Self {
            spent: 0,
            limit,
            exhausted: false,
        }
    }

    /// Budget par défaut d'un texte de `len` octets : linéaire,
    /// [`Work::BASE`] + [`Work::PER_BYTE`] × `len`.
    #[must_use]
    pub fn for_text(len: usize) -> Self {
        let len = u64::try_from(len).unwrap_or(u64::MAX);
        Self::new(
            Self::PER_BYTE
                .saturating_mul(len)
                .saturating_add(Self::BASE),
        )
    }

    /// Pas dépensés.
    #[must_use]
    pub const fn spent(&self) -> u64 {
        self.spent
    }

    /// Plafond.
    #[must_use]
    pub const fn limit(&self) -> u64 {
        self.limit
    }

    /// Le budget a-t-il été dépassé ?
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        self.exhausted
    }

    /// `Err` si le budget a été dépassé.
    ///
    /// # Errors
    /// [`Exhausted`].
    pub const fn check(&self) -> Result<(), Exhausted> {
        if self.exhausted {
            Err(Exhausted {
                spent: self.spent,
                limit: self.limit,
            })
        } else {
            Ok(())
        }
    }

    /// Dépense `n` pas ; `false` dès que le budget est dépassé (et
    /// ensuite toujours). Public pour que les crates qui appellent la mise
    /// en forme (mise en page) comptent leur travail dans le même budget.
    pub fn spend(&mut self, n: usize) -> bool {
        self.spent = self
            .spent
            .saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if self.spent > self.limit {
            self.exhausted = true;
        }
        !self.exhausted
    }

    /// Marque le budget comme épuisé (une borne de mémoire est atteinte).
    pub const fn exhaust(&mut self) {
        self.exhausted = true;
    }
}
