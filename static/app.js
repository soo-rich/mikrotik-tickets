// Petites améliorations de confort. L'essentiel de l'application marche sans ce fichier.

// Demande confirmation, puis empêche un double envoi.
document.addEventListener("submit", (e) => {
  const question = e.submitter?.dataset.confirme ?? e.target.dataset.confirme;
  if (question && !confirm(question)) {
    e.preventDefault();
    return;
  }
  const bouton = e.submitter;
  if (bouton && e.target.dataset.attente) {
    // Après l'envoi, sinon la valeur du bouton ne serait pas transmise.
    setTimeout(() => {
      bouton.dataset.texte = bouton.textContent;
      bouton.disabled = true;
      bouton.textContent = e.target.dataset.attente;
    });
  }
});

// Bouton « précédent » du navigateur : la page revient telle quelle, on réactive tout.
addEventListener("pageshow", () => {
  for (const b of document.querySelectorAll("button[data-texte]")) {
    b.disabled = false;
    b.textContent = b.dataset.texte;
  }
});

// Listes qui s'appliquent dès qu'on les change.
for (const liste of document.querySelectorAll("[data-envoi]")) {
  liste.addEventListener("change", () => liste.form.submit());
}

// Cases à cocher. « Tout cocher » ne touche que les lignes visibles.
const compteur = document.querySelector("[data-coches]");
const compter = () => {
  if (compteur) compteur.textContent = document.querySelectorAll('input[name="id"]:checked').length;
};
document.querySelector("[data-tout]")?.addEventListener("change", (e) => {
  for (const c of document.querySelectorAll('tbody tr:not([hidden]) input[name="id"]')) {
    c.checked = e.target.checked;
  }
  compter();
});
document.addEventListener("change", compter);

// Recherche dans un tableau.
for (const champ of document.querySelectorAll("[data-filtre]")) {
  const lignes = [...document.querySelectorAll(champ.dataset.filtre + " tbody tr")];
  const textes = lignes.map((l) => l.textContent.toLowerCase());
  champ.addEventListener("input", () => {
    const cherche = champ.value.trim().toLowerCase();
    lignes.forEach((ligne, i) => {
      ligne.hidden = !textes[i].includes(cherche);
      // Une ligne cachée ne doit pas rester cochée : elle serait modifiée sans être vue.
      const c = ligne.querySelector('input[name="id"]');
      if (ligne.hidden && c) c.checked = false;
    });
    compter();
  });
  champ.addEventListener("keydown", (e) => e.key === "Enter" && e.preventDefault());
}

// Dans l'appli Android, print() n'existe pas : l'appli fournit sa propre impression.
document.querySelector("[data-imprimer]")?.addEventListener("click", () => {
  if (window.AppAndroid) AppAndroid.imprimer();
  else print();
});
document.querySelector("[data-retour]")?.addEventListener("click", () => history.back());

// Met à jour les ventes en arrière-plan, puis recharge la page.
const synchro = document.querySelector("[data-synchro]");
if (synchro) {
  synchro.textContent = "Mise à jour des ventes…";
  fetch(synchro.dataset.synchro, { method: "POST" })
    .then((r) => {
      if (r.status !== 204) throw new Error();
      location.reload();
    })
    .catch(() => {
      synchro.textContent = "Les ventes n'ont pas pu être mises à jour : routeur injoignable.";
    });
}
