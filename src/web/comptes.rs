//! Comptes du hotspot et clients connectés.

use super::*;
use crate::{
    duree,
    hotspot::{self, Action, Actif, Etat, Utilisateur},
};
use axum::{Form, extract::Query};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Filtre {
    #[serde(default)]
    profil: String,
    #[serde(default)]
    etat: String,
}

#[derive(Template)]
#[template(path = "comptes.html")]
struct PageComptes {
    cadre: Cadre,
    routeur: Routeur,
    comptes: Vec<Utilisateur>,
    profils: Vec<String>,
    filtre: Filtre,
    etats: [Etat; 4],
}

pub async fn liste(ctx: Contexte, Query(filtre): Query<Filtre>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let profils = hotspot::profils(&mut c).await?.into_iter().map(|p| p.nom).collect();
    let choisi = (!filtre.profil.is_empty()).then_some(filtre.profil.as_str());
    let mut comptes = hotspot::utilisateurs(&mut c, choisi).await?;
    comptes.retain(|u| {
        u.nom != "default-trial" && (filtre.etat.is_empty() || u.etat().cle() == filtre.etat)
    });
    afficher(PageComptes {
        cadre: ctx.cadre("Comptes", "comptes")?,
        routeur,
        comptes,
        profils,
        filtre,
        etats: [Etat::Neuf, Etat::EnCours, Etat::Expire, Etat::Desactive],
    })
}

/// Action sur les comptes cochés. Le champ `id` est répété, d'où la lecture manuelle.
pub async fn agir(ctx: Contexte, corps: String) -> Page {
    let mut ids = Vec::new();
    let mut action = None;
    let mut filtre = (String::new(), String::new());
    for (nom, valeur) in form_urlencoded::parse(corps.as_bytes()) {
        match nom.as_ref() {
            "id" => ids.push(valeur.into_owned()),
            "action" => action = Action::depuis_cle(&valeur),
            "profil" => filtre.0 = valeur.into_owned(),
            "etat" => filtre.1 = valeur.into_owned(),
            _ => {}
        }
    }
    let routeur = ctx.routeur()?.clone();
    let suite = form_urlencoded::Serializer::new(String::new())
        .append_pair("profil", &filtre.0)
        .append_pair("etat", &filtre.1)
        .finish();
    let adresse = format!("/r/{}/comptes?{suite}", routeur.id);
    let Some(action) = action else {
        return Err(ErreurWeb::saisie("Action inconnue."));
    };
    if ids.is_empty() {
        return Ok(ctx.aller_erreur(&adresse, "Coche d'abord un ou plusieurs comptes."));
    }
    let nombre = ids.len();
    jusqu_au_bout(async move {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::agir(&mut c, action, &ids).await
    })
    .await??;
    let fait = match action {
        Action::Activer => "activé(s)",
        Action::Desactiver => "désactivé(s)",
        Action::RemettreAZero => "remis à zéro",
        Action::Supprimer => "supprimé(s)",
    };
    Ok(ctx.aller(&adresse, format!("{nombre} compte(s) {fait}.")))
}

#[derive(Template)]
#[template(path = "compte.html")]
struct PageCompte {
    cadre: Cadre,
    routeur: Routeur,
    u: Utilisateur,
    profils: Vec<String>,
    serveurs: Vec<String>,
}

pub async fn nouveau(ctx: Contexte) -> Page {
    page_compte(ctx, None).await
}

pub async fn fiche(ctx: Contexte, Path((_, id)): Path<(i64, String)>) -> Page {
    page_compte(ctx, Some(id)).await
}

async fn page_compte(ctx: Contexte, id: Option<String>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let u = match &id {
        Some(id) => hotspot::utilisateur(&mut c, id).await?,
        None => Utilisateur::default(),
    };
    let profils = hotspot::profils(&mut c).await?.into_iter().map(|p| p.nom).collect();
    let mut serveurs = hotspot::noms(&mut c, "/ip/hotspot").await?;
    serveurs.insert(0, "all".into());
    let titre = if id.is_some() { "Modifier le compte" } else { "Nouveau compte" };
    afficher(PageCompte { cadre: ctx.cadre(titre, "comptes")?, routeur, u, profils, serveurs })
}

#[derive(Deserialize)]
pub struct Saisie {
    nom: String,
    mot_de_passe: String,
    profil: String,
    serveur: String,
    mac: String,
    temps: String,
    donnees: String,
    unite: String,
    commentaire: String,
}

impl Saisie {
    /// Vérifie la saisie. `donnees` vide garde la limite `octets_actuels`.
    fn verifier(self) -> Result<Utilisateur, ErreurWeb> {
        let nom = self.nom.trim().to_string();
        if nom.is_empty() {
            return Err(ErreurWeb::saisie("Donne un nom au compte."));
        }
        Ok(Utilisateur {
            nom,
            mot_de_passe: self.mot_de_passe,
            profil: self.profil,
            serveur: self.serveur,
            mac: self.mac.trim().to_uppercase(),
            temps_limite: lire_duree(&self.temps, "Temps de connexion")?,
            octets_limite: lire_octets(&self.donnees, &self.unite)?,
            commentaire: self.commentaire.trim().to_string(),
            ..Default::default()
        })
    }
}

pub async fn ajouter(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut u = s.verifier()?;
    // Ce préfixe déclenche le calcul de l'expiration à la première connexion.
    let genre = if u.nom == u.mot_de_passe { "vc" } else { "up" };
    u.commentaire = format!("{genre}-{}", u.commentaire);
    if u.temps_limite.is_empty() {
        u.temps_limite = ctx.app.base.temps(routeur.id)?.remove(&u.profil).unwrap_or_default();
    }
    let mut c = hotspot::connecter(&routeur).await?;
    hotspot::ajouter_utilisateur(&mut c, &u).await?;
    Ok(ctx.aller(&format!("/r/{}/comptes", routeur.id), format!("Compte « {} » créé.", u.nom)))
}

pub async fn modifier(
    ctx: Contexte,
    Path((_, id)): Path<(i64, String)>,
    Form(s): Form<Saisie>,
) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut apres = s.verifier()?;
    let mut c = hotspot::connecter(&routeur).await?;
    let avant = hotspot::utilisateur(&mut c, &id).await?;
    // Le formulaire arrondit la limite de données : on garde l'exacte si rien n'a changé.
    if octets(&avant.octets_limite) == octets(&apres.octets_limite) {
        apres.octets_limite = avant.octets_limite;
    }
    if duree::secondes(&avant.temps_limite).unwrap_or(0)
        == duree::secondes(&apres.temps_limite).unwrap_or(0)
    {
        apres.temps_limite = avant.temps_limite.clone();
    }
    hotspot::modifier_utilisateur(&mut c, &avant, &apres).await?;
    Ok(ctx.aller(&format!("/r/{}/comptes/{id}", routeur.id), "Compte enregistré."))
}

#[derive(Template)]
#[template(path = "connectes.html")]
struct PageConnectes {
    cadre: Cadre,
    routeur: Routeur,
    actifs: Vec<Actif>,
}

pub async fn connectes(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let actifs = hotspot::actifs(&mut c).await?;
    afficher(PageConnectes { cadre: ctx.cadre("Clients connectés", "connectes")?, routeur, actifs })
}

#[derive(Deserialize)]
pub struct Identifiant {
    id: String,
}

pub async fn deconnecter(ctx: Contexte, Form(s): Form<Identifiant>) -> Page {
    let routeur = ctx.routeur()?;
    let mut c = hotspot::connecter(routeur).await?;
    hotspot::deconnecter(&mut c, &s.id).await?;
    Ok(ctx.aller(&format!("/r/{}/connectes", routeur.id), "Client déconnecté."))
}
