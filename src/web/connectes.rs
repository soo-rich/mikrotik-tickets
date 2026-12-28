//! Clients connectés en ce moment.

use super::*;
use crate::{
    duree,
    hotspot::{self, Actif, Utilisateur},
};
use axum::Form;
use chrono::{Local, NaiveDateTime};
use serde::Deserialize;
use std::collections::HashMap;

pub struct Client {
    pub id: String,
    pub code: String,
    pub profil: String,
    pub ip: String,
    pub mac: String,
    pub octets: u64,
    pub reste: String,
}

/// Complète la liste du routeur avec le profil et l'expiration de chaque compte.
pub(super) fn clients(actifs: Vec<Actif>, comptes: &[Utilisateur]) -> Vec<Client> {
    let comptes: HashMap<&str, &Utilisateur> =
        comptes.iter().map(|u| (u.nom.as_str(), u)).collect();
    let maintenant = Local::now().naive_local();
    actifs
        .into_iter()
        .map(|a| {
            let compte = comptes.get(a.utilisateur.as_str());
            Client {
                profil: compte.map_or(String::new(), |u| u.profil.clone()),
                reste: reste(&a.reste, compte.and_then(|u| u.expiration()), maintenant),
                id: a.id,
                code: a.utilisateur,
                ip: a.adresse,
                mac: a.mac,
                octets: a.octets,
            }
        })
        .collect()
}

/// Le client s'arrête à la première des deux limites : temps de connexion ou date d'expiration.
fn reste(session: &str, expiration: Option<NaiveDateTime>, maintenant: NaiveDateTime) -> String {
    let expiration = expiration.map(|e| (e - maintenant).num_seconds().max(0) as u64);
    match duree::secondes(session).into_iter().chain(expiration).min() {
        Some(secondes) => duree::courte(secondes),
        None => "illimité".into(),
    }
}

page!(PageConnectes, "bureau/connectes.html", "mobile/connectes.html" {
    clients: Vec<Client>,
    sous_titre: String,
});

pub async fn page(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?;
    let mut c = hotspot::connecter(routeur).await?;
    let actifs = hotspot::actifs(&mut c).await?;
    let clients = clients(actifs, &hotspot::utilisateurs(&mut c, None).await?);
    let sous_titre = match clients.len() {
        0 => format!("Personne en ligne sur {}", routeur.nom),
        n => format!("{} en ligne sur {}", nb(n, "client"), routeur.nom),
    };
    afficher(PageConnectes { cadre: ctx.cadre("Connectés", "connectes"), clients, sous_titre })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temps_restant() {
        let maintenant = duree::expiration("2026-12-28 10:00:00").unwrap();
        let demain = duree::expiration("2026-12-29 11:00:00");
        assert_eq!(reste("5h12m", None, maintenant), "5 h 12");
        assert_eq!(reste("5h12m", demain, maintenant), "5 h 12");
        assert_eq!(reste("2d", demain, maintenant), "1 j 1 h");
        assert_eq!(reste("", demain, maintenant), "1 j 1 h");
        assert_eq!(reste("", None, maintenant), "illimité");
    }
}
