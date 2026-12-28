//! Tableau de bord, réglages des routeurs et journal.

use super::*;
use crate::{base::Total, hotspot};
use axum::Form;
use serde::Deserialize;

pub async fn accueil(ctx: Contexte) -> Page {
    let adresse = match ctx.app.base.routeurs()?.first() {
        Some(r) => format!("/r/{}", r.id),
        None => "/routeurs/nouveau".to_string(),
    };
    Ok(Redirect::to(&adresse).into_response())
}

#[derive(Template)]
#[template(path = "tableau.html")]
struct PageTableau {
    cadre: Cadre,
    routeur: Routeur,
    etat: Result<hotspot::EtatRouteur, String>,
    jour: Total,
    mois: Total,
    a_synchroniser: bool,
}

pub async fn tableau_de_bord(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    // Un routeur éteint ne doit pas empêcher de voir les ventes.
    let etat = async {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::etat(&mut c).await
    }
    .await
    .map_err(|e| e.to_string());
    let maintenant = chrono::Local::now();
    let base = &ctx.app.base;
    afficher(PageTableau {
        jour: base.total(routeur.id, &maintenant.format("%Y-%m-%d").to_string())?,
        mois: base.total(routeur.id, &maintenant.format("%Y-%m").to_string())?,
        a_synchroniser: etat.is_ok() && ventes::a_synchroniser(&ctx.app, routeur.id)?,
        cadre: ctx.cadre("Tableau de bord", "tableau")?,
        etat,
        routeur,
    })
}

#[derive(Template)]
#[template(path = "journal.html")]
struct PageJournal {
    cadre: Cadre,
    lignes: Vec<(String, String)>,
}

pub async fn journal(ctx: Contexte) -> Page {
    let mut c = hotspot::connecter(ctx.routeur()?).await?;
    let lignes = hotspot::journal(&mut c).await?;
    afficher(PageJournal { cadre: ctx.cadre("Journal", "journal")?, lignes })
}

#[derive(Template)]
#[template(path = "reglages.html")]
struct PageReglages {
    cadre: Cadre,
    telephone: bool,
    adresse: Option<String>,
}

pub async fn reglages(ctx: Contexte) -> Page {
    afficher(PageReglages {
        cadre: ctx.cadre("Réglages", "general")?,
        telephone: ctx.app.base.acces_telephone()?,
        adresse: adresse_locale().map(|ip| format!("http://{ip}:{}", ctx.app.port)),
    })
}

/// Adresse de cet ordinateur sur le réseau. Rien n'est envoyé : `connect` sur un
/// socket UDP demande seulement au système quelle interface il utiliserait.
fn adresse_locale() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.168.88.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip())
}

#[derive(Deserialize)]
pub struct Telephone {
    actif: Option<String>,
}

pub async fn acces_telephone(ctx: Contexte, Form(s): Form<Telephone>) -> Page {
    ctx.app.base.definir_acces_telephone(s.actif.is_some())?;
    let texte = if s.actif.is_some() { "Accès par téléphone activé." } else { "Accès par téléphone désactivé." };
    Ok(ctx.aller("/reglages", texte))
}

#[derive(Template)]
#[template(path = "routeur.html")]
struct PageRouteur {
    cadre: Cadre,
    r: Routeur,
}

pub async fn nouveau(ctx: Contexte) -> Page {
    let r = Routeur { monnaie: "Fcfa".into(), utilisateur: "admin".into(), ..Default::default() };
    afficher(PageRouteur { cadre: ctx.cadre("Nouveau routeur", "general")?, r })
}

pub async fn modifier(ctx: Contexte) -> Page {
    let r = ctx.routeur()?.clone();
    afficher(PageRouteur { cadre: ctx.cadre("Réglages du routeur", "routeur")?, r })
}

#[derive(Deserialize)]
pub struct Saisie {
    nom: String,
    hote: String,
    utilisateur: String,
    /// Vide : garder l'ancien.
    mot_de_passe: String,
    hotspot: String,
    dns: String,
    monnaie: String,
    telephone: String,
}

pub async fn enregistrer(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let ancien = ctx.routeur.clone().unwrap_or_default();
    let propre = |texte: String| texte.trim().to_string();
    let hote = propre(s.hote);
    if hote.is_empty() || hote.contains(['/', ' ']) {
        return Err(ErreurWeb::saisie("Adresse invalide : écris par exemple 192.168.88.1."));
    }
    let nouveau = Routeur {
        id: ancien.id,
        nom: propre(s.nom),
        hote,
        utilisateur: propre(s.utilisateur),
        mot_de_passe: if s.mot_de_passe.is_empty() { ancien.mot_de_passe } else { s.mot_de_passe },
        hotspot: propre(s.hotspot),
        dns: propre(s.dns).trim_start_matches("http://").trim_end_matches('/').to_string(),
        monnaie: propre(s.monnaie),
        telephone: propre(s.telephone),
    };
    if nouveau.nom.is_empty() {
        return Err(ErreurWeb::saisie("Donne un nom au routeur."));
    }
    if ctx.app.base.routeurs()?.iter().any(|r| r.nom == nouveau.nom && r.id != nouveau.id) {
        return Err(ErreurWeb::saisie("Un autre routeur porte déjà ce nom."));
    }
    let id = ctx.app.base.enregistrer_routeur(&nouveau)?;
    Ok(ctx.aller(&format!("/r/{id}/reglages"), "Réglages enregistrés."))
}

pub async fn tester(ctx: Contexte) -> Page {
    let r = ctx.routeur()?;
    let adresse = format!("/r/{}/reglages", r.id);
    Ok(match hotspot::connecter(r).await {
        Ok(_) => ctx.aller(&adresse, "Connexion au routeur réussie."),
        Err(e) => ctx.aller_erreur(&adresse, e.to_string()),
    })
}

pub async fn supprimer(ctx: Contexte) -> Page {
    let r = ctx.routeur()?;
    ctx.app.base.supprimer_routeur(r.id)?;
    Ok(ctx.aller("/reglages", format!("« {} » retiré de l'application.", r.nom)))
}
