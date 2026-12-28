//! Modèle des tickets, et page à imprimer.

use super::*;
use crate::{
    duree,
    hotspot::{self, Utilisateur},
    preferences::{Couleur, Modele, Papier},
    scripts::Forfait,
};
use axum::{Form, extract::Query};
use qrcode::{QrCode, render::svg};
use serde::Deserialize;

// --- Modèle ---

page!(PageModeles, "bureau/modeles.html", "mobile/modeles.html" {
    m: Modele,
});

pub async fn modeles(ctx: Contexte) -> Page {
    let m = ctx.app.base.modele()?;
    afficher(PageModeles { cadre: ctx.cadre("Modèles", "modeles"), m })
}

#[derive(Deserialize)]
pub struct SaisieModele {
    papier: Papier,
    couleur: Couleur,
    titre: String,
    pied: String,
    prix: Option<String>,
    duree: Option<String>,
    qr: Option<String>,
}

pub async fn enregistrer_modele(ctx: Contexte, Form(s): Form<SaisieModele>) -> Page {
    let couper = |texte: &str, taille| texte.trim().chars().take(taille).collect::<String>();
    ctx.app.base.definir_modele(&Modele {
        papier: s.papier,
        couleur: s.couleur,
        titre: couper(&s.titre, 22),
        pied: couper(&s.pied, 40),
        prix: s.prix.is_some(),
        duree: s.duree.is_some(),
        qr: s.qr.is_some(),
    })?;
    Ok(ctx.aller("/modeles", "Modèle enregistré."))
}

// --- Impression ---

struct Ticket {
    code: String,
    /// Vide pour un ticket à code unique.
    mot_de_passe: String,
    duree: String,
    prix: String,
    qr: String,
}

page!(PageImpression, "commun/imprimer.html", "commun/imprimer.html" {
    m: Modele,
    titre: String,
    pied: String,
    telephone: String,
    sans_adresse: bool,
    tickets: Vec<Ticket>,
});

#[derive(Deserialize)]
pub struct Lot {
    lot: String,
}

pub async fn imprimer_lot(ctx: Contexte, Query(l): Query<Lot>) -> Page {
    let mut c = hotspot::connecter(ctx.routeur()?).await?;
    let comptes = hotspot::tickets_du_lot(&mut c, &l.lot).await?;
    page_impression(ctx, c, comptes).await
}

/// Tickets cochés dans la liste : le champ `id` est répété.
pub async fn imprimer_choix(ctx: Contexte, corps: String) -> Page {
    let ids: Vec<String> = form_urlencoded::parse(corps.as_bytes())
        .filter(|(nom, _)| nom == "id")
        .map(|(_, id)| id.into_owned())
        .collect();
    let mut c = hotspot::connecter(ctx.routeur()?).await?;
    let mut comptes = hotspot::utilisateurs(&mut c, None).await?;
    comptes.retain(|u| ids.contains(&u.id));
    page_impression(ctx, c, comptes).await
}

async fn page_impression(ctx: Contexte, mut c: routeros::Client, comptes: Vec<Utilisateur>) -> Page {
    let routeur = ctx.routeur()?.clone();
    if comptes.is_empty() {
        return Err(ErreurWeb::introuvable("Aucun ticket à imprimer : ils ont peut-être été utilisés ou supprimés."));
    }
    // Le prix et la validité viennent du profil de chaque ticket.
    let mut forfaits: HashMap<String, Forfait> = HashMap::new();
    for p in hotspot::profils(&mut c).await? {
        if comptes.iter().any(|u| u.profil == p.nom) {
            let script = forfaits::script_connu(&ctx.app, routeur.id, &p.id, &mut c).await?;
            forfaits.insert(p.nom, Forfait::depuis_script(&script).unwrap_or_default());
        }
    }
    let m = ctx.app.base.modele()?;
    let inconnu = Forfait::default();
    let tickets = comptes
        .iter()
        .map(|u| {
            let forfait = forfaits.get(&u.profil).unwrap_or(&inconnu);
            let prix = forfait.prix_affiche();
            Ok(Ticket {
                code: u.nom.clone(),
                mot_de_passe: u.mot_de_passe_distinct().to_string(),
                duree: if m.duree { detail(u, forfait) } else { String::new() },
                prix: if m.prix && prix > 0 { texte::argent(prix, &ctx.preferences.monnaie) } else { String::new() },
                qr: if m.qr && !routeur.dns.is_empty() { qr(&routeur.dns, u)? } else { String::new() },
            })
        })
        .collect::<Result<Vec<_>, ErreurWeb>>()?;
    afficher(PageImpression {
        cadre: ctx.cadre("Impression", "tickets"),
        titre: m.titre_pour(&routeur),
        pied: m.pied_pour(&routeur),
        sans_adresse: m.qr && routeur.dns.is_empty(),
        telephone: routeur.telephone,
        m,
        tickets,
    })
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
