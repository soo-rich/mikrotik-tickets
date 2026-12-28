//! Accueil de la session d'un routeur, et menu « Plus » du téléphone.

use super::*;
use crate::{
    base::Total,
    duree,
    hotspot::{self, Etat, EtatRouteur},
};
use connectes::Client;
use ventes::Barre;

/// Ce qui vient du routeur : absent s'il est éteint.
struct Direct {
    routeur: EtatRouteur,
    clients: Vec<Client>,
    /// Tickets jamais utilisés.
    stock: usize,
    /// Profils dont le stock est bas.
    bas: Vec<(String, usize)>,
}

impl Direct {
    /// Pourcentages d'utilisation, pour les barres du tableau « Routeur ».
    fn jauges(&self) -> [(&'static str, u64); 3] {
        let r = &self.routeur;
        [
            ("Processeur", r.processeur.parse().unwrap_or(0)),
            ("Mémoire", occupation(r.memoire_libre, r.memoire_totale)),
            ("Stockage", occupation(r.disque_libre, r.disque_total)),
        ]
    }
}

/// Pourcentage utilisé.
fn occupation(libre: u64, total: u64) -> u64 {
    (total.saturating_sub(libre) * 100).checked_div(total).unwrap_or(0)
}

page!(PageAccueil, "bureau/accueil.html", "mobile/accueil.html" {
    routeur: Routeur,
    sous_titre: String,
    direct: Result<Direct, String>,
    jour: Total,
    mois: Total,
    profils_du_jour: Vec<Total>,
    barres: Vec<Barre>,
    a_synchroniser: bool,
});

pub async fn page(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    // Un routeur éteint ne doit pas empêcher de voir les ventes.
    let direct = lire(&ctx, &routeur).await.map_err(|e| e.texte);
    let maintenant = chrono::Local::now();
    let aujourdhui = maintenant.date_naive();
    let base = &ctx.app.base;
    let semaine = ventes::Periode::Semaine;
    let (debut, fin) = semaine.limites(aujourdhui);
    let ventes = base.ventes(routeur.id, &debut.to_string(), &fin.to_string())?;
    let du_jour: Vec<_> =
        ventes.iter().filter(|v| v.date == aujourdhui.to_string()).cloned().collect();

    let date = texte::majuscule(&texte::date_longue(aujourdhui));
    let depuis = direct.as_ref().map(|d| en_ligne_depuis(&d.routeur.allume_depuis));
    let sous_titre = match depuis {
        Ok(depuis) if ctx.mobile => format!("En ligne depuis {depuis}"),
        Ok(depuis) => format!("{date}, routeur en ligne depuis {depuis}"),
        Err(_) if ctx.mobile => "Hors ligne".to_string(),
        Err(_) => format!("{date}, routeur hors ligne"),
    };
    afficher(PageAccueil {
        cadre: ctx.cadre("Accueil", "accueil"),
        sous_titre,
        a_synchroniser: direct.is_ok() && ventes::a_synchroniser(&ctx.app, routeur.id)?,
        direct,
        jour: base.total(routeur.id, &aujourdhui.to_string())?,
        mois: base.total(routeur.id, &maintenant.format("%Y-%m").to_string())?,
        profils_du_jour: ventes::par_profil(&du_jour),
        barres: ventes::barres(&semaine, &ventes, maintenant.naive_local()),
        routeur,
    })
}

async fn lire(ctx: &Contexte, routeur: &Routeur) -> Result<Direct, ErreurWeb> {
    let mut c = hotspot::connecter(routeur).await?;
    let etat = hotspot::etat(&mut c).await?;
    let comptes = hotspot::utilisateurs(&mut c, None).await?;
    let clients = connectes::clients(hotspot::actifs(&mut c).await?, &comptes);
    let en_stock = forfaits::stocks(&comptes);
    let mut bas = Vec::new();
    if ctx.preferences.alerte_stock {
        for p in hotspot::profils(&mut c).await?.into_iter().filter(|p| !p.par_defaut) {
            let nombre = en_stock.get(&p.nom).copied().unwrap_or(0);
            if nombre < ctx.preferences.seuil {
                bas.push((p.nom, nombre));
            }
        }
    }
    Ok(Direct {
        routeur: etat,
        clients,
        stock: comptes.iter().filter(|u| u.etat() == Etat::Neuf && !u.systeme()).count(),
        bas,
    })
}

/// "1w5d3h" → "12 jours"
fn en_ligne_depuis(duree: &str) -> String {
    let secondes = duree::secondes(duree).unwrap_or(0);
    match (secondes / 86_400, secondes / 3_600) {
        (0, 0) => nb(secondes / 60, "minute"),
        (0, heures) => nb(heures, "heure"),
        (jours, _) => nb(jours, "jour"),
    }
}

page!(PagePlus, "mobile/plus.html", "mobile/plus.html" {
    connectes: Option<u64>,
    jour: Total,
});

/// Menu du téléphone. Sur PC, tout est déjà dans la colonne de gauche.
pub async fn plus(ctx: Contexte) -> Page {
    let routeur = ctx.routeur()?.clone();
    let connectes = async {
        let mut c = hotspot::connecter(&routeur).await?;
        hotspot::nombre_connectes(&mut c).await
    };
    let jour = chrono::Local::now().format("%Y-%m-%d").to_string();
    afficher(PagePlus {
        cadre: ctx.cadre("Plus", "plus"),
        connectes: connectes.await.ok(),
        jour: ctx.app.base.total(routeur.id, &jour)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etat_du_routeur() {
        assert_eq!(en_ligne_depuis("1w5d3h"), "12 jours");
        assert_eq!(en_ligne_depuis("1h20m"), "1 heure");
        assert_eq!(en_ligne_depuis("5m3s"), "5 minutes");
        assert_eq!(occupation(54, 100), 46);
        assert_eq!(occupation(0, 0), 0);
    }
}
