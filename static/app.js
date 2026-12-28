// Petites interactions. L'essentiel fonctionne aussi sans JavaScript.
"use strict";

const $ = (selecteur, dans = document) => dans.querySelector(selecteur);
const $$ = (selecteur, dans = document) => [...dans.querySelectorAll(selecteur)];
const monnaie = document.body.dataset.monnaie || "";
// Mêmes espaces que `argent` côté Rust : "12 500 F".
const argent = (n) => `${String(n).replace(/\B(?=(\d{3})+$)/g, "\u00a0")}\u00a0${monnaie}`.trim();
const pluriel = (n, mot) => `${n} ${mot}${n > 1 ? "s" : ""}`;

// --- Listes : recherche, onglets d'état et pages ---

for (const liste of $$("[data-liste]")) {
  const lignes = $$("[data-texte]", liste);
  const recherche = $("[data-recherche]");
  const onglets = $$("[data-onglet]");
  const parPage = Number(liste.dataset.parPage) || Infinity;
  const pages = $("[data-pages]");
  let genre = "";
  let numero = 0;

  const afficher = () => {
    const mot = (recherche?.value || "").trim().toLowerCase();
    const choisies = lignes.filter(
      (l) => (!genre || l.dataset.genre === genre) && l.dataset.texte.toLowerCase().includes(mot),
    );
    const derniere = Math.max(0, Math.ceil(choisies.length / parPage) - 1);
    numero = Math.min(numero, derniere);
    const debut = derniere ? numero * parPage : 0;
    const visibles = new Set(choisies.slice(debut, debut + parPage));
    for (const l of lignes) {
      l.hidden = !visibles.has(l);
      // Une ligne cachée ne doit pas rester cochée : elle serait imprimée ou supprimée.
      const coche = l.hidden && $("input[type=checkbox]", l);
      if (coche) coche.checked = false;
    }
    $("[data-vide]").hidden = choisies.length > 0;
    if (pages) {
      pages.hidden = !derniere;
      $("span", pages).textContent = `${debut + 1} à ${debut + visibles.size} sur ${choisies.length}`;
      $("[data-page='-1']", pages).disabled = numero === 0;
      $("[data-page='1']", pages).disabled = numero === derniere;
    }
    compterCoches();
  };
  recherche?.addEventListener("input", () => { numero = 0; afficher(); });
  for (const o of onglets) {
    o.addEventListener("click", () => {
      genre = o.dataset.onglet;
      numero = 0;
      onglets.forEach((autre) => autre.setAttribute("aria-pressed", autre === o));
      afficher();
    });
  }
  pages?.addEventListener("click", (e) => {
    numero += Number(e.target.dataset.page || 0);
    afficher();
  });
  afficher();
}

// --- Cases à cocher ---

function compterCoches() {
  const nombre = $$("input[name=id]:checked").length;
  for (const b of $$("[data-coches]")) {
    b.disabled = nombre === 0;
    if (b.dataset.coches) b.lastChild.textContent = nombre ? `${b.dataset.coches} (${nombre})` : b.dataset.coches;
  }
  const tout = $("[data-tout]");
  if (tout) tout.checked = nombre > 0 && nombre === $$("[data-texte]:not([hidden]) input[name=id]").length;
}
document.addEventListener("change", (e) => {
  if (e.target.matches("[data-tout]")) {
    $$("[data-texte]:not([hidden]) input[name=id]").forEach((c) => { c.checked = e.target.checked; });
  }
  if (e.target.matches("[data-tout], input[name=id]")) compterCoches();
  if (e.target.matches("[data-envoi]")) e.target.form.requestSubmit();
});

// --- Clics ---

document.addEventListener("click", (e) => {
  const bouton = e.target.closest("button, a");
  // Un menu ouvert se ferme quand on clique ailleurs.
  for (const menu of $$("details.points[open]")) {
    if (!menu.contains(e.target)) menu.open = false;
  }
  const arme = $(".sur");
  if (arme && arme !== bouton) desarmer(arme);
  if (e.target.matches(".tiroir > div")) e.target.parentElement.open = false;
  if (!bouton) return;
  // Une action définitive demande deux clics sur le même bouton.
  if (bouton.dataset.confirme && !bouton.classList.contains("sur")) {
    e.preventDefault();
    bouton.dataset.avant = bouton.textContent;
    bouton.textContent = bouton.dataset.confirme;
    bouton.classList.add("sur");
    return;
  }
  if ("fermer" in bouton.dataset) bouton.closest("details").open = false;
  if ("retour" in bouton.dataset) history.back();
  if ("imprimer" in bouton.dataset) window.AppAndroid ? AppAndroid.imprimer() : print();
});
function desarmer(bouton) {
  bouton.textContent = bouton.dataset.avant;
  bouton.classList.remove("sur");
}

// Évite d'envoyer deux fois un formulaire lent.
document.addEventListener("submit", (e) => {
  const bouton = e.submitter;
  if (!bouton || e.defaultPrevented) return;
  setTimeout(() => {
    bouton.disabled = true;
    if (e.target.dataset.attente) bouton.textContent = e.target.dataset.attente;
  });
});
// Retour en arrière : la page peut revenir de la mémoire avec ses boutons bloqués.
addEventListener("pageshow", (e) => { if (e.persisted) location.reload(); });

// --- Déconnexion automatique : la page quitte l'écran en même temps que la session ---

const minutes = Number(document.body.dataset.deconnexion);
if (minutes) setTimeout(() => location.replace("/connexion"), minutes * 60000 + 2000);

// --- Routeurs : l'état arrive après la liste ---

const routeurs = $$("[data-etat]");
if (routeurs.length) {
  const bilan = { vendu: 0, connectes: 0, enLigne: 0, recus: 0 };
  for (const ligne of routeurs) {
    fetch(ligne.dataset.etat)
      .then((r) => (r.ok && !r.redirected ? r.json() : Promise.reject()))
      .catch(() => ({ en_ligne: false, connectes: 0, vendu: Number(ligne.dataset.vendu), erreur: "" }))
      .then((etat) => {
        const voyant = $(".voyant", ligne);
        voyant.className = `voyant ${etat.en_ligne ? "oui" : "non"}`;
        voyant.textContent = etat.en_ligne ? "En ligne" : "Hors ligne";
        voyant.title = etat.erreur;
        $("[data-connectes]", ligne).textContent =
          "court" in $("[data-connectes]", ligne).dataset ? etat.connectes
            : etat.en_ligne ? pluriel(etat.connectes, "connecté") : "";
        $("[data-vendu-ligne]", ligne).textContent = argent(etat.vendu);
        const ouvrir = $("[data-ouvrir]", ligne);
        if (ouvrir && !etat.en_ligne) {
          ouvrir.textContent = "Réessayer";
          ouvrir.href = "/";
        }
        bilan.vendu += etat.vendu;
        bilan.connectes += etat.connectes;
        bilan.enLigne += etat.en_ligne;
        bilan.recus += 1;
        $("[data-total-connectes]").textContent = bilan.connectes;
        const mots = $("[data-pluriel]");
        if (mots) mots.textContent = bilan.connectes > 1 ? "clients connectés" : "client connecté";
        $("[data-total-en-ligne]").textContent = bilan.enLigne;
        if (bilan.recus === routeurs.length) $("[data-total-vendu]").textContent = argent(bilan.vendu);
      });
  }
}

// --- Ventes : mise à jour depuis le routeur, puis nouvel affichage ---

const synchro = $("[data-synchro]");
if (synchro) {
  synchro.hidden = false;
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

// --- Générer : prix du lot et aperçu ---

const generer = $("#generer");
if (generer) {
  const quantite = $("#quantite");
  const ALPHABETS = {
    "melange-maj": "23456789ABCDEFGHJKLMNPRSTUVWXYZ",
    "melange-min": "23456789abcdefghijkmnprstuvwxyz",
    chiffres: "23456789",
  };
  const tirer = (alphabet, n) =>
    Array.from({ length: n }, () => alphabet[Math.floor(Math.random() * alphabet.length)]).join("");
  // Seulement des exemples : les vrais codes sont tirés par le programme Rust.
  const exemple = (style, n) => {
    if (ALPHABETS[style]) return tirer(ALPHABETS[style], n);
    const lettres = ALPHABETS[style === "majuscules" ? "melange-maj" : "melange-min"].slice(8);
    const chiffres = Math.max(1, Math.floor(n / 2));
    return tirer(lettres, n - chiffres) + tirer(ALPHABETS.chiffres, chiffres);
  };
  const nombre = () => Math.max(1, Math.min(500, Math.floor(Number(quantite.value)) || 1));

  const actualiser = () => {
    const n = nombre();
    const profil = generer.elements.profil.length ? $("input[name=profil]:checked") : generer.elements.profil;
    const prix = profil?.dataset.prix;
    $("[data-valeur]").textContent = prix ? argent(n * Number(prix)) : "Prix à lire";
    $("[data-creer]").textContent = `Générer ${pluriel(n, "ticket")}`;
    const apercus = $$("[data-apercu]");
    apercus.forEach((t, i) => {
      t.hidden = i >= n;
      $("[data-profil]", t).textContent = profil?.value || "";
      $("[data-prix-ticket]", t).textContent = prix ? argent(prix) : "";
    });
    const reste = $("[data-reste]");
    if (reste) {
      reste.hidden = n <= apercus.length;
      reste.textContent = `et ${pluriel(n - apercus.length, "autre")} sur la planche`;
    }
  };
  const tirerExemples = () => {
    const style = $("[name=style]").value;
    const longueur = Number($("[name=longueur]").value);
    const deux = $("[name=genre]:checked").value === "deux";
    for (const t of $$("[data-apercu]")) {
      $(".code", t).textContent = $("[name=prefixe]").value + exemple(style, longueur);
      $(".mdp", t).hidden = !deux;
      $(".mdp", t).textContent = `mdp ${tirer(ALPHABETS.chiffres, longueur)}`;
    }
  };
  for (const b of $$("[data-ajouter]")) {
    b.addEventListener("click", () => {
      const n = nombre() + Number(b.dataset.ajouter);
      quantite.value = Math.max(1, Math.min(500, nombre() === 1 && n > 1 ? 5 : n));
      actualiser();
    });
  }
  generer.addEventListener("input", (e) => {
    actualiser();
    if (["style", "longueur", "genre", "prefixe"].includes(e.target.name)) tirerExemples();
  });
  actualiser();
  tirerExemples();
}

// --- Modèle de ticket : aperçu ---

const modele = $("#modele");
if (modele) {
  const actualiser = () => {
    const v = modele.elements;
    const couleur = v.couleur.value;
    const papier = v.papier.value;
    const apercu = $(".apercu");
    apercu.className = `apercu ${papier === "rouleau" ? "blanc" : couleur}`;
    $(".titre", apercu).textContent = v.titre.value || "Nom du Wi-Fi du routeur";
    $(".pied", apercu).textContent = v.pied.value || "Connexion sur son adresse";
    $("[data-duree]", apercu).textContent = v.duree.checked ? "1 jour" : "";
    $("[data-prix]", apercu).textContent = v.prix.checked ? argent(200) : "";
    $(".milieu", apercu).hidden = !v.duree.checked && !v.prix.checked;
    const feuille = $(".feuille");
    if (feuille) {
      const [nombre, texte] = {
        "a4-3": [24, "24 tickets par page A4"],
        "a4-4": [40, "40 tickets par page A4"],
        rouleau: [3, "Rouleau de 58 mm"],
      }[papier];
      feuille.dataset.papier = papier;
      feuille.replaceChildren(...Array.from({ length: nombre }, () => {
        const i = document.createElement("i");
        i.className = papier === "rouleau" ? "blanc" : couleur;
        return i;
      }));
      $("[data-feuille]").textContent = texte;
    }
  };
  modele.addEventListener("input", actualiser);
  actualiser();
}

// --- Ticket ouvert sur le téléphone ---

const feuillet = $(".feuillet");
if (feuillet) {
  let ouvert = null;
  document.addEventListener("click", (e) => {
    const rang = e.target.closest("[data-ticket]");
    if (!rang) return;
    ouvert = rang.dataset;
    $("h2", feuillet).textContent = `Ticket ${ouvert.statut.toLowerCase()}`;
    $("[data-profil]", feuillet).textContent = ouvert.profil;
    $("[data-prix-ticket]", feuillet).textContent = ouvert.prix;
    $(".code", feuillet).textContent = ouvert.ticket;
    $(".mdp", feuillet).hidden = !ouvert.mdp;
    $(".mdp", feuillet).textContent = `mdp ${ouvert.mdp}`;
    $("[data-expire]", feuillet).hidden = !ouvert.expire;
    $("[data-expire]", feuillet).textContent = `Expire le ${ouvert.expire}`;
    $("[name=id]", feuillet).value = ouvert.id;
    $("[data-fiche]", feuillet).href = `${feuillet.dataset.adresse}/${encodeURIComponent(ouvert.id)}`;
    $("[data-copier]", feuillet).textContent = "Copier le code";
    feuillet.showModal();
  });
  feuillet.addEventListener("click", (e) => { if (e.target === feuillet) feuillet.close(); });
  $("[data-fermer-feuillet]").addEventListener("click", () => feuillet.close());

  $("[data-copier]").addEventListener("click", async (e) => {
    e.target.textContent = (await copier(ouvert.ticket)) ? "Code copié" : "Copie impossible";
  });
  $("[data-partager]").addEventListener("click", async () => {
    const texte = [
      `Votre code Wi-Fi : ${ouvert.ticket}`,
      ouvert.mdp && `Mot de passe : ${ouvert.mdp}`,
      [ouvert.profil, ouvert.prix].filter(Boolean).join(", "),
      $(".pied", feuillet).textContent,
    ].filter(Boolean).join("\n");
    if (window.AppAndroid?.partager) AppAndroid.partager(texte);
    else if (navigator.share) navigator.share({ text: texte }).catch(() => {});
    else location.href = `sms:?body=${encodeURIComponent(texte)}`;
  });
}
async function copier(texte) {
  try {
    await navigator.clipboard.writeText(texte);
    return true;
  } catch {
    // Depuis un autre appareil, la page n'est pas chiffrée : seule l'ancienne méthode marche.
    const zone = document.createElement("textarea");
    zone.value = texte;
    ($("dialog[open]") || document.body).append(zone);
    zone.select();
    const fait = document.execCommand("copy");
    zone.remove();
    return fait;
  }
}

// --- Restaurer une sauvegarde ---

const restaurer = $("[data-restaurer]");
if (restaurer) {
  const fichier = $("input[type=file]", restaurer);
  $("button", restaurer).addEventListener("click", () => fichier.click());
  fichier.addEventListener("change", async () => {
    if (!fichier.files.length) return;
    $("[name=contenu]", restaurer).value = await fichier.files[0].text();
    restaurer.submit();
  });
}

// --- Mot de passe oublié (appli Android) : le téléphone demande l'empreinte ou le code ---

const oublie = $("[data-oublie]");
if (oublie && window.AppAndroid?.motDePasseOublie) {
  oublie.hidden = false;
  oublie.addEventListener("click", () => AppAndroid.motDePasseOublie());
}
