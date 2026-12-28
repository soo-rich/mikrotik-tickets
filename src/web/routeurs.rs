//! Page d'accueil de l'application : la liste des routeurs, et leur formulaire.

use super::*;
use crate::{base::Total, hotspot};
use axum::{Form, Json};
use serde::{Deserialize, Serialize};

struct Ligne {
    routeur: Routeur,
    jour: Total,
}

page!(PageRouteurs, "bureau/routeurs.html", "mobile/routeurs.html" {
    lignes: Vec<Ligne>,
    vendu: i64,
    /// Formulaire ouvert par-dessus la liste, s'il y en a un.
    formulaire: Option<Routeur>,
});

pub async fn liste(ctx: Contexte) -> Page {
    page_routeurs(ctx, None)
}

pub async fn nouveau(ctx: Contexte) -> Page {
    page_routeurs(ctx, Some(Routeur::default()))
}

pub async fn modifier(mut ctx: Contexte) -> Page {
    // Le formulaire s'ouvre sur la liste, pas dans la session du routeur.
    let routeur = ctx.routeur.take();
    page_routeurs(ctx, routeur)
}

fn page_routeurs(ctx: Contexte, formulaire: Option<Routeur>) -> Page {
    let base = &ctx.app.base;
    let jour = chrono::Local::now().format("%Y-%m-%d").to_string();
    let lignes = base
        .routeurs()?
        .into_iter()
        .map(|routeur| Ok(Ligne { jour: base.total(routeur.id, &jour)?, routeur }))
        .collect::<Result<Vec<_>, ErreurWeb>>()?;
    afficher(PageRouteurs {
        cadre: ctx.cadre("Routeurs", "routeurs"),
        vendu: lignes.iter().map(|l| l.jour.montant).sum(),
        lignes,
        formulaire,
    })
}

/// État d'un routeur, demandé par `app.js` une fois la liste affichée :
/// un routeur éteint ne retarde donc pas la page.
#[derive(Serialize)]
pub struct Etat {
    en_ligne: bool,
    connectes: u64,
    vendu: i64,
    erreur: String,
}

pub async fn etat(ctx: Contexte) -> Result<Json<Etat>, ErreurWeb> {
    let routeur = ctx.routeur()?.clone();
    let connectes = async {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::nombre_connectes(&mut c).await
    }
    .await;
    if connectes.is_ok() && ventes::a_synchroniser(&ctx.app, routeur.id)? {
        // Un échec laisse simplement les ventes déjà connues.
        let (app, routeur) = (ctx.app.clone(), routeur.clone());
        let _ = jusqu_au_bout(async move { ventes::synchroniser(&app, &routeur).await }).await?;
    }
    let jour = chrono::Local::now().format("%Y-%m-%d").to_string();
    Ok(Json(Etat {
        en_ligne: connectes.is_ok(),
        connectes: *connectes.as_ref().unwrap_or(&0),
        vendu: ctx.app.base.total(routeur.id, &jour)?.montant,
        erreur: connectes.err().map(|e| e.to_string()).unwrap_or_default(),
    }))
}

#[derive(Deserialize)]
pub struct Saisie {
    nom: String,
    hote: String,
    utilisateur: String,
    /// Vide : garder l'ancien.
    mot_de_passe: String,
    dns: String,
    hotspot: String,
    telephone: String,
}

pub async fn enregistrer(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let ancien = ctx.routeur.clone().unwrap_or_default();
    let propre = |texte: String| texte.trim().to_string();
    let hote = propre(s.hote);
    if hote.is_empty() || hote.contains(['/', ' ']) {
        return Err(ErreurWeb::saisie("Adresse invalide : écrivez par exemple 192.168.88.1."));
    }
    let nouveau = Routeur {
        id: ancien.id,
        nom: propre(s.nom),
        hote,
        utilisateur: propre(s.utilisateur),
        mot_de_passe: if s.mot_de_passe.is_empty() { ancien.mot_de_passe } else { s.mot_de_passe },
        hotspot: propre(s.hotspot),
        dns: propre(s.dns).trim_start_matches("http://").trim_end_matches('/').to_string(),
        telephone: propre(s.telephone),
    };
    if nouveau.nom.is_empty() {
        return Err(ErreurWeb::saisie("Donnez un nom au routeur."));
    }
    if ctx.app.base.routeurs()?.iter().any(|r| r.nom == nouveau.nom && r.id != nouveau.id) {
        return Err(ErreurWeb::saisie("Un autre routeur porte déjà ce nom."));
    }
    ctx.app.base.enregistrer_routeur(&nouveau)?;
    Ok(ctx.aller("/", format!("Routeur « {} » enregistré.", nouveau.nom)))
}

pub async fn supprimer(ctx: Contexte) -> Page {
    let r = ctx.routeur()?;
    ctx.app.base.supprimer_routeur(r.id)?;
    Ok(ctx.aller("/", format!("« {} » retiré de l'application.", r.nom)))
}
