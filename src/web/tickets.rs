//! Création, impression et suppression des lots de tickets.

use super::*;
use crate::{
    codes::Style,
    duree,
    hotspot::{self, Action, Demande, ResumeLot, Utilisateur},
    scripts::Forfait,
};
use axum::{Form, extract::Query};
use qrcode::{QrCode, render::svg};
use serde::Deserialize;

const QUANTITE_MAX: usize = 500;

#[derive(Template)]
#[template(path = "generer.html")]
struct PageGenerer {
    cadre: Cadre,
    profils: Vec<String>,
    serveurs: Vec<String>,
    styles: [Style; 5],
}

pub async fn formulaire(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let profils = hotspot::profils(&mut c).await?;
    let mut serveurs = hotspot::noms(&mut c, "/ip/hotspot").await?;
    serveurs.insert(0, "all".into());
    afficher(PageGenerer {
        cadre: ctx.cadre("Créer des tickets", "generer")?,
        profils: profils.into_iter().filter(|p| !p.par_defaut).map(|p| p.nom).collect(),
        serveurs,
        styles: Style::TOUS,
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
        return Err(ErreurWeb::saisie(format!("Choisis entre 1 et {QUANTITE_MAX} tickets.")));
    }
    if !(3..=12).contains(&s.longueur) {
        return Err(ErreurWeb::saisie("La longueur doit être entre 3 et 12."));
    }
    let prefixe = s.prefixe.trim().to_string();
    if prefixe.len() > 10 || !prefixe.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(ErreurWeb::saisie("Préfixe : 10 lettres ou chiffres au maximum, sans accent."));
    }
    let mut temps_limite = lire_duree(&s.temps, "Temps de connexion")?;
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
        octets_limite: lire_octets(&s.donnees, &s.unite)?,
        commentaire: s.commentaire.trim().chars().take(40).collect(),
    };
    let id = routeur.id;
    let lot = jusqu_au_bout(async move {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::generer(&mut c, &demande).await
    })
    .await??;
    let adresse = format!("/r/{id}/lots");
    Ok(match lot.erreur {
        None => ctx.aller(&adresse, format!("{} ticket(s) créé(s) : lot {}", lot.crees, lot.nom)),
        Some(e) => ctx.aller_erreur(
            &adresse,
            format!("Arrêt après {} ticket(s) sur {} (lot {}). {e}", lot.crees, s.quantite, lot.nom),
        ),
    })
}

#[derive(Template)]
#[template(path = "lots.html")]
struct PageLots {
    cadre: Cadre,
    routeur: Routeur,
    lots: Vec<ResumeLot>,
}

pub async fn lots(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let mut c = hotspot::connecter(&routeur).await?;
    let lots = hotspot::lots(&hotspot::utilisateurs(&mut c, None).await?);
    afficher(PageLots { cadre: ctx.cadre("Lots à imprimer", "lots")?, routeur, lots })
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
    Ok(ctx.aller(&format!("/r/{id}/lots"), format!("{nombre} ticket(s) supprimé(s) du lot {nom}.")))
}

#[derive(Deserialize)]
pub struct ChoixImpression {
    #[serde(default)]
    lot: String,
    /// Identifiant d'un seul compte, à la place d'un lot.
    #[serde(default)]
    compte: String,
    #[serde(default)]
    format: String,
}

struct Ticket {
    numero: usize,
    nom: String,
    mot_de_passe: String,
    code_unique: bool,
    detail: String,
    prix: String,
    qr: String,
}

#[derive(Template)]
#[template(path = "imprimer.html")]
struct PageImpression {
    routeur: Routeur,
    choix: ChoixImpression,
    tickets: Vec<Ticket>,
    date: String,
}

pub async fn imprimer(ctx: Contexte, Query(mut choix): Query<ChoixImpression>) -> Page {
    let routeur = ctx.routeur()?.clone();
    if !["petit", "qr", "thermique"].contains(&choix.format.as_str()) {
        choix.format = "petit".into();
    }
    let mut c = hotspot::connecter(&routeur).await?;
    let comptes = if choix.compte.is_empty() {
        hotspot::tickets_du_lot(&mut c, &choix.lot).await?
    } else {
        vec![hotspot::utilisateur(&mut c, &choix.compte).await?]
    };
    let Some(premier) = comptes.first() else {
        return Err(ErreurWeb::introuvable("Ce lot n'a plus de ticket non utilisé."));
    };

    // Le prix et la validité viennent du forfait.
    let profil = hotspot::profils(&mut c).await?.into_iter().find(|p| p.nom == premier.profil);
    let forfait = match profil {
        Some(p) => {
            let script = forfaits::script_connu(&ctx.app, routeur.id, &p.id, &mut c).await?;
            Forfait::depuis_script(&script).unwrap_or_default()
        }
        None => Forfait::default(),
    };
    let avec_qr = choix.format != "petit" && !routeur.dns.is_empty();
    let tickets = comptes
        .iter()
        .enumerate()
        .map(|(i, u)| {
            Ok(Ticket {
                numero: i + 1,
                nom: u.nom.clone(),
                mot_de_passe: u.mot_de_passe.clone(),
                code_unique: u.nom == u.mot_de_passe,
                detail: detail(u, &forfait),
                prix: match forfait.prix_affiche() {
                    0 => String::new(),
                    prix => argent(prix, &routeur.monnaie),
                },
                qr: if avec_qr { qr(&routeur.dns, u)? } else { String::new() },
            })
        })
        .collect::<Result<Vec<_>, ErreurWeb>>()?;
    let date = chrono::Local::now().format("%d/%m/%Y %H:%M").to_string();
    afficher(PageImpression { routeur, choix, tickets, date })
}

/// "7 jours · 1 heure · 500 Mo" : validité, temps de connexion, données.
fn detail(u: &Utilisateur, forfait: &Forfait) -> String {
    let mut parties = Vec::new();
    let validite = duree::secondes(&forfait.validite).unwrap_or(0);
    let temps = duree::secondes(&u.temps_limite).unwrap_or(0);
    if validite > 0 {
        parties.push(duree::en_francais(&forfait.validite));
    }
    // Inutile d'écrire deux fois la même durée.
    if temps > 0 && temps != validite {
        parties.push(duree::en_francais(&u.temps_limite));
    }
    if u.octets_limite > 0 {
        parties.push(octets(&u.octets_limite));
    }
    parties.join(" · ")
}

/// QR code qui ouvre la page de connexion du hotspot, déjà remplie.
fn qr(dns: &str, u: &Utilisateur) -> Result<String, ErreurWeb> {
    let suite = form_urlencoded::Serializer::new(String::new())
        .append_pair("username", &u.nom)
        .append_pair("password", &u.mot_de_passe)
        .finish();
    let code = QrCode::new(format!("http://{dns}/login?{suite}"))
        .map_err(|e| ErreurWeb::saisie(format!("QR code impossible : {e}")))?;
    let image = code.render::<svg::Color>().quiet_zone(false).min_dimensions(120, 120).build();
    // On retire l'en-tête XML, inutile à l'intérieur d'une page HTML.
    Ok(image.find("<svg").map_or(image.clone(), |debut| image[debut..].to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_du_ticket() {
        let forfait = Forfait { validite: "7d".into(), ..Default::default() };
        let mut u = Utilisateur { temps_limite: "1w".into(), ..Default::default() };
        assert_eq!(detail(&u, &forfait), "7 jours");
        u.temps_limite = "5h".into();
        u.octets_limite = 524_288_000;
        assert_eq!(detail(&u, &forfait), "7 jours · 5 heures · 500\u{a0}Mo");
    }

    #[test]
    fn qr_en_svg() {
        let u = Utilisateur { nom: "abc42".into(), mot_de_passe: "abc42".into(), ..Default::default() };
        assert!(qr("wifi.net", &u).unwrap().starts_with("<svg"));
    }
}
