// Bascule des maquettes (hors rendu : ne sert qu'à feuilleter). Les réglages
// passent d'une page à l'autre par l'adresse (?theme=…&schema=…&taille=…).
(function () {
  const racine = document.documentElement;
  const cles = ["theme", "schema", "taille", "etat"];
  const q = new URLSearchParams(location.search);
  // Une planche (« libre ») n'a pas d'écran : elle garde sa taille mais transmet celle reçue.
  const libre = racine.dataset.taille === "libre";
  let taille = q.get("taille");
  if (taille !== "720" && taille !== "1080") taille = null;
  for (const k of cles) if (k !== "taille" && q.get(k)) racine.dataset[k] = q.get(k);
  if (!taille) taille = window.innerWidth < 1900 ? "720" : "1080";
  if (!libre) racine.dataset.taille = taille;
  function synchroniser() {
    document.querySelectorAll("[data-regle]").forEach((b) => {
      const v = b.dataset.regle === "taille" ? taille : racine.dataset[b.dataset.regle];
      b.setAttribute("aria-pressed", String(v === b.dataset.valeur));
    });
    const p = new URLSearchParams();
    if (!libre) taille = racine.dataset.taille;
    for (const k of ["theme", "schema"]) if (racine.dataset[k]) p.set(k, racine.dataset[k]);
    p.set("taille", taille);
    document.querySelectorAll("a[data-lien]").forEach((a) => { a.search = p.toString(); });
    if (racine.dataset.etat) p.set("etat", racine.dataset.etat);
    try { history.replaceState(null, "", "?" + p.toString()); } catch (_) { /* file:// */ }
  }
  document.addEventListener("click", (e) => {
    const b = e.target.closest("[data-regle]");
    if (!b) return;
    if (b.dataset.regle === "taille") {
      taille = b.dataset.valeur;
      if (!libre) racine.dataset.taille = taille;
    } else {
      racine.dataset[b.dataset.regle] = b.dataset.valeur;
    }
    synchroniser();
  });
  synchroniser();
})();
