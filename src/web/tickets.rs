//! Création et suppression des lots de tickets.

use super::*;
use crate::{
    codes::Style,
    hotspot::{self, Action, Demande, ResumeLot, Utilisateur},
};
use axum::{Form, extract::Query};
use forfaits::LigneProfil;
use serde::Deserialize;

const QUANTITE_MAX: usize = 500;

page!(PageGenerer, "bureau/generer.html", "mobile/generer.html" {
    routeur: Routeur,
    profils: Vec<LigneProfil>,
    serveurs: Vec<String>,
    styles: [Style; 5],
    pied: String,
    /// Le lot qui vient d'être créé.
    fait: Option<LotCree>,
});

struct LotCree {
    nom: String,
    tickets: Vec<Utilisateur>,
    prix: String,
}

#[derive(Deserialize)]
pub struct Apres {
    #[serde(default)]
    lot: String,
}

pub async fn formulaire(ctx: Contexte, Query(apres): Query<Apres>) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let mut profils = forfaits::lignes(&ctx.app, routeur.id, &mut c, &[]).await?;
    profils.retain(|p| !p.profil.par_defaut);
    let mut serveurs = hotspot::noms(&mut c, "/ip/hotspot").await?;
    serveurs.insert(0, "all".into());
    let fait = if apres.lot.is_empty() {
        None
    } else {
        let tickets = hotspot::tickets_du_lot(&mut c, &apres.lot).await?;
        let profil = tickets.first().map_or("", |t| &t.profil);
        let prix = profils.iter().find(|p| p.profil.nom == profil).and_then(LigneProfil::prix);
        let prix = prix.map_or(String::new(), |p| texte::argent(p, &ctx.preferences.monnaie));
        (!tickets.is_empty()).then_some(LotCree { nom: apres.lot, tickets, prix })
    };
    afficher(PageGenerer {
        cadre: ctx.cadre("Générer des tickets", "generer"),
        pied: ctx.app.base.modele()?.pied_pour(&routeur),
        routeur,
        profils,
        serveurs,
        styles: [
            Style::MelangeMajuscules,
            Style::MelangeMinuscules,
            Style::MajusculesChiffres,
            Style::MinusculesChiffres,
            Style::Chiffres,
        ],
        fait,
    })
}

#[derive(Deserialize)]
pub struct Saisie {
    quantite: usize,
    profil: String,
    genre: String,
    style: String,
    longueur: usize,
    prefixe: String,
    serveur: String,
    temps: String,
    donnees: String,
    unite: String,
    commentaire: String,
}

pub async fn generer(ctx: Contexte, Form(s): Form<Saisie>) -> Page {
    let routeur = ctx.routeur()?.clone();
    if !(1..=QUANTITE_MAX).contains(&s.quantite) {
        return Err(ErreurWeb::saisie(format!("Choisissez entre 1 et {QUANTITE_MAX} tickets.")));
    }
    if !(3..=12).contains(&s.longueur) {
        return Err(ErreurWeb::saisie("La longueur doit être entre 3 et 12."));
    }
    let prefixe = s.prefixe.trim().to_string();
    if prefixe.len() > 10 || !prefixe.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(ErreurWeb::saisie("Préfixe : 10 lettres ou chiffres au maximum, sans accent."));
    }
    let mut temps_limite = texte::lire_duree(&s.temps, "Temps de connexion")?;
    if temps_limite.is_empty() {
        temps_limite = ctx.app.base.temps(routeur.id)?.remove(&s.profil).unwrap_or_default();
    }
    let demande = Demande {
        quantite: s.quantite,
        code_unique: s.genre != "deux",
        style: Style::depuis_cle(&s.style).ok_or_else(|| ErreurWeb::saisie("Style inconnu."))?,
        longueur: s.longueur,
        prefixe,
        serveur: s.serveur,
        profil: s.profil,
        temps_limite,
        octets_limite: texte::lire_octets(&s.donnees, &s.unite)?,
        commentaire: s.commentaire.trim().chars().take(40).collect(),
    };
    let id = routeur.id;
    let profil = demande.profil.clone();
    let lot = jusqu_au_bout(async move {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::generer(&mut c, &demande).await
    })
    .await??;
    ctx.noter(format!("{} « {profil} » {}", nb(lot.crees, "ticket"), if lot.crees > 1 { "créés" } else { "créé" }));
    let suite = form_urlencoded::Serializer::new(String::new()).append_pair("lot", &lot.nom).finish();
    let adresse = format!("/r/{id}/generer?{suite}");
    Ok(match lot.erreur {
        None => Redirect::to(&adresse).into_response(), // la page affiche le lot
        Some(e) => ctx.aller_erreur(
            &adresse,
            format!("Arrêt après {} sur {}. {e}", nb(lot.crees, "ticket"), s.quantite),
        ),
    })
}

page!(PageLots, "bureau/lots.html", "mobile/lots.html" {
    routeur: Routeur,
    lots: Vec<ResumeLot>,
});

pub async fn lots(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let lots = hotspot::lots(&hotspot::utilisateurs(&mut c, None).await?);
    afficher(PageLots { cadre: ctx.cadre("Lots", "tickets"), routeur, lots })
}

#[derive(Deserialize)]
pub struct ChoixLot {
    lot: String,
}

/// Supprime les tickets jamais utilisés d'un lot. Les tickets vendus sont conservés.
pub async fn supprimer_lot(ctx: Contexte, Form(s): Form<ChoixLot>) -> Page {
    let routeur = ctx.routeur()?.clone();
    if !(s.lot.starts_with("vc-") || s.lot.starts_with("up-")) {
        return Err(ErreurWeb::saisie("Ce n'est pas un lot de tickets."));
    }
    let id = routeur.id;
    let nom = s.lot.clone();
    let nombre = jusqu_au_bout(async move {
        let mut c = hotspot::connecter(&routeur).await?;
        let tickets = hotspot::tickets_du_lot(&mut c, &s.lot).await?;
        let ids: Vec<String> = tickets.into_iter().map(|t| t.id).collect();
        hotspot::agir(&mut c, Action::Supprimer, &ids).await?;
        Ok::<_, routeros::Erreur>(ids.len())
    })
    .await??;
    let fait = nb(nombre, "ticket supprimé");
    ctx.noter(format!("{fait} du lot {nom}"));
    Ok(ctx.aller(&format!("/r/{id}/lots"), format!("{fait} du lot {nom}.")))
}
