//! Liste des tickets, et fiche d'un ticket.

use super::*;
use crate::{
    duree,
    hotspot::{self, Action, Etat, Utilisateur},
};
use axum::{Form, extract::Query};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Filtre {
    /// Texte déjà écrit dans la recherche, par exemple le nom d'un lot.
    #[serde(default)]
    q: String,
}

struct Ligne {
    u: Utilisateur,
    etat: Etat,
    prix: String,
    /// "28/12" si le ticket n'a jamais servi : ensuite, le routeur remplace le nom du lot.
    cree: String,
}

page!(PageTickets, "bureau/tickets.html", "mobile/tickets.html" {
    routeur: Routeur,
    lignes: Vec<Ligne>,
    filtre: Filtre,
    desactives: bool,
    pied: String,
});

pub async fn liste(ctx: Contexte, Query(filtre): Query<Filtre>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let comptes = hotspot::utilisateurs(&mut c, None).await?;
    let prix: HashMap<String, String> = forfaits::lignes(&ctx.app, routeur.id, &mut c, &[])
        .await?
        .into_iter()
        .filter_map(|l| Some((l.prix()?, l.profil.nom)))
        .map(|(prix, nom)| (nom, texte::argent(prix, &ctx.preferences.monnaie)))
        .collect();
    let mut lignes: Vec<Ligne> = comptes
        .into_iter()
        .filter(|u| !u.systeme())
        .map(|u| Ligne {
            etat: u.etat(),
            prix: prix.get(&u.profil).cloned().unwrap_or_default(),
            cree: hotspot::date_du_lot(&u.commentaire)
                .map_or(String::new(), |d| d.format("%d/%m").to_string()),
            u,
        })
        .collect();
    // Les derniers créés d'abord : le routeur ajoute à la fin.
    lignes.reverse();
    afficher(PageTickets {
        cadre: ctx.cadre("Tickets", "tickets"),
        desactives: lignes.iter().any(|l| l.etat == Etat::Desactive),
        pied: ctx.app.base.modele()?.pied_pour(&routeur),
        routeur,
        lignes,
        filtre,
    })
}

/// Action sur les comptes cochés. Le champ `id` est répété, d'où la lecture manuelle.
pub async fn agir(ctx: Contexte, corps: String) -> Page {
    let mut ids = Vec::new();
    let mut action = None;
    for (nom, valeur) in form_urlencoded::parse(corps.as_bytes()) {
        match nom.as_ref() {
            "id" => ids.push(valeur.into_owned()),
            "action" => action = Action::depuis_cle(&valeur),
            _ => {}
        }
    }
    let routeur = ctx.routeur()?.clone();
    let adresse = format!("/r/{}/tickets", routeur.id);
    let Some(action) = action else {
        return Err(ErreurWeb::saisie("Action inconnue."));
    };
    if ids.is_empty() {
        return Ok(ctx.aller_erreur(&adresse, "Cochez d'abord un ou plusieurs tickets."));
    }
    let nombre = ids.len();
    jusqu_au_bout(async move {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::agir(&mut c, action, &ids).await
    })
    .await??;
    let fait = match action {
        Action::Activer => "ticket activé",
        Action::Desactiver => "ticket désactivé",
        Action::RemettreAZero => "ticket remis",
        Action::Supprimer => "ticket supprimé",
    };
    let suite = if action == Action::RemettreAZero { " à zéro" } else { "" };
    let fait = format!("{}{suite}", nb(nombre, fait));
    ctx.noter(fait.clone());
    Ok(ctx.aller(&adresse, format!("{fait}.")))
}

page!(PageTicket, "bureau/ticket.html", "mobile/ticket.html" {
    routeur: Routeur,
    u: Utilisateur,
    profils: Vec<String>,
    serveurs: Vec<String>,
});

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
    let titre = if id.is_some() { "Modifier le ticket" } else { "Nouveau ticket" };
    afficher(PageTicket { cadre: ctx.cadre(titre, "tickets"), routeur, u, profils, serveurs })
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
            return Err(ErreurWeb::saisie("Donnez un code au ticket."));
        }
        Ok(Utilisateur {
            nom,
            mot_de_passe: self.mot_de_passe,
            profil: self.profil,
            serveur: self.serveur,
            mac: self.mac.trim().to_uppercase(),
            temps_limite: texte::lire_duree(&self.temps, "Temps de connexion")?,
            octets_limite: texte::lire_octets(&self.donnees, &self.unite)?,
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
    ctx.noter(format!("Ticket {} créé", u.nom));
    Ok(ctx.aller(&format!("/r/{}/tickets", routeur.id), format!("Ticket « {} » créé.", u.nom)))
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
    Ok(ctx.aller(&format!("/r/{}/tickets/{id}", routeur.id), "Ticket enregistré."))
}
