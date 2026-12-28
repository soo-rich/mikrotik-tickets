//! Paramètres de l'application, sauvegarde et restauration.

use super::*;
use crate::preferences::Sauvegarde;
use axum::Form;
use serde::Deserialize;

page!(PageParametres, "bureau/parametres.html", "mobile/parametres.html" {
    p: Preferences,
    telephone: bool,
    adresse: Option<String>,
});

pub async fn page(ctx: Contexte) -> Page {
    afficher(PageParametres {
        cadre: ctx.cadre("Paramètres", "parametres"),
        p: ctx.preferences.clone(),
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
pub struct Saisie {
    utilisateur: String,
    /// Vide : garder l'ancien mot de passe.
    nouveau: String,
    #[serde(default)]
    actuel: String,
    #[serde(default)]
    confirmation: String,
    deconnexion: u64,
    monnaie: String,
    alerte_stock: Option<String>,
    seuil: String,
}

pub async fn enregistrer(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let refuser = |texte: &str| Ok(ctx.aller_erreur("/parametres", texte));
    let utilisateur = s.utilisateur.trim().to_string();
    if utilisateur.is_empty() {
        return refuser("Donnez un nom d'utilisateur.");
    }
    let Ok(seuil) = s.seuil.trim().parse() else {
        return refuser("Seuil invalide : écrivez un nombre entier.");
    };
    if !Preferences::DECONNEXIONS.iter().any(|(m, _)| *m == s.deconnexion)
        || !Preferences::MONNAIES.iter().any(|(cle, _)| *cle == s.monnaie)
    {
        return refuser("Choix inconnu.");
    }
    if !s.nouveau.is_empty() {
        if let Err(e) = acces::verifier_nouveau(&s.nouveau, &s.confirmation) {
            return refuser(&e);
        }
        if !acces::verifier(&ctx.app, s.actuel).await? {
            return refuser("Le mot de passe actuel est incorrect. Rien n'a été modifié.");
        }
        acces::definir(&ctx.app, s.nouveau).await?;
        // Les autres appareils doivent se reconnecter.
        ctx.app.sessions().retain(|jeton, _| *jeton == ctx.jeton);
    }
    ctx.app.base.definir_preferences(&Preferences {
        utilisateur,
        deconnexion: s.deconnexion,
        monnaie: s.monnaie,
        alerte_stock: s.alerte_stock.is_some(),
        seuil,
    })?;
    if let Some(session) = ctx.app.sessions().get_mut(&ctx.jeton) {
        session.prolonger(s.deconnexion);
    }
    Ok(ctx.aller("/parametres", "Modifications enregistrées."))
}

#[derive(Deserialize)]
pub struct Telephone {
    actif: Option<String>,
}

pub async fn acces_telephone(ctx: Contexte, Form(s): Form<Telephone>) -> Page {
    ctx.app.base.definir_acces_telephone(s.actif.is_some())?;
    let texte = match s.actif {
        Some(_) => "Accès par téléphone activé.",
        None => "Accès par téléphone désactivé.",
    };
    Ok(ctx.aller("/parametres", texte))
}

pub async fn sauvegarder(ctx: Contexte) -> Page {
    let sauvegarde = Sauvegarde::creer(&ctx.app.base)?;
    let texte = serde_json::to_string_pretty(&sauvegarde).map_err(anyhow::Error::from)?;
    let nom = format!("guichet-wifi-{}.json", chrono::Local::now().format("%Y-%m-%d"));
    let entetes = [
        (header::CONTENT_TYPE, "application/json".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\"")),
    ];
    Ok((entetes, texte).into_response())
}

#[derive(Deserialize)]
pub struct Fichier {
    /// Contenu du fichier choisi, lu par `app.js`.
    contenu: String,
}

pub async fn restaurer(ctx: Contexte, Form(f): Form<Fichier>) -> Page {
    let Ok(sauvegarde) = serde_json::from_str::<Sauvegarde>(&f.contenu) else {
        return Ok(ctx.aller_erreur("/parametres", "Ce fichier n'est pas une sauvegarde de Guichet WiFi."));
    };
    Ok(match sauvegarde.restaurer(&ctx.app.base) {
        Ok(n) => ctx.aller("/parametres", format!("Sauvegarde restaurée : {}.", nb(n, "routeur"))),
        Err(e) => ctx.aller_erreur("/parametres", format!("Restauration impossible : {e:#}.")),
    })
}
