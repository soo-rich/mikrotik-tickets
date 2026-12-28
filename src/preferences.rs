//! Choix valables pour toute l'application : préférences, modèle de ticket, sauvegarde.

use crate::base::{Base, Routeur};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Nom à saisir pour se connecter.
    pub utilisateur: String,
    /// Minutes sans activité avant la déconnexion. 0 : jamais.
    pub deconnexion: u64,
    pub monnaie: String,
    pub alerte_stock: bool,
    /// Nombre de tickets par profil sous lequel le stock est jugé bas.
    pub seuil: usize,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            utilisateur: "admin".into(),
            deconnexion: 30,
            monnaie: "F".into(),
            alerte_stock: true,
            seuil: 20,
        }
    }
}

impl Preferences {
    pub const DECONNEXIONS: [(u64, &str); 4] =
        [(15, "15 minutes"), (30, "30 minutes"), (60, "1 heure"), (0, "Jamais")];
    pub const MONNAIES: [(&str, &str); 4] = [
        ("F", "Franc CFA (F)"),
        ("GHS", "Cedi (GHS)"),
        ("NGN", "Naira (NGN)"),
        ("EUR", "Euro (EUR)"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Papier {
    #[serde(rename = "a4-3")]
    TroisColonnes,
    #[serde(rename = "a4-4")]
    QuatreColonnes,
    #[serde(rename = "rouleau")]
    Rouleau,
}

impl Papier {
    pub const TOUS: [Papier; 3] = [Papier::TroisColonnes, Papier::QuatreColonnes, Papier::Rouleau];

    pub fn cle(self) -> &'static str {
        match self {
            Papier::TroisColonnes => "a4-3",
            Papier::QuatreColonnes => "a4-4",
            Papier::Rouleau => "rouleau",
        }
    }

    pub fn texte(self) -> &'static str {
        match self {
            Papier::TroisColonnes => "A4, 3 colonnes",
            Papier::QuatreColonnes => "A4, 4 colonnes",
            Papier::Rouleau => "Rouleau 58 mm",
        }
    }

    /// Tickets par page. Le rouleau n'a pas de pages : tout se suit.
    pub fn par_page(self) -> usize {
        match self {
            Papier::TroisColonnes => 24,
            Papier::QuatreColonnes => 40,
            Papier::Rouleau => usize::MAX,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Couleur {
    Jaune,
    Blanc,
    Vert,
    Bleu,
}

impl Couleur {
    pub const TOUTES: [Couleur; 4] = [Couleur::Jaune, Couleur::Blanc, Couleur::Vert, Couleur::Bleu];

    pub fn cle(self) -> &'static str {
        match self {
            Couleur::Jaune => "jaune",
            Couleur::Blanc => "blanc",
            Couleur::Vert => "vert",
            Couleur::Bleu => "bleu",
        }
    }

    pub fn texte(self) -> &'static str {
        match self {
            Couleur::Jaune => "Jaune",
            Couleur::Blanc => "Blanc",
            Couleur::Vert => "Vert",
            Couleur::Bleu => "Bleu",
        }
    }
}

/// Apparence des tickets imprimés.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Modele {
    pub papier: Papier,
    pub couleur: Couleur,
    /// Vide : le nom du Wi-Fi du routeur.
    pub titre: String,
    /// Vide : l'adresse de la page de connexion du routeur.
    pub pied: String,
    pub prix: bool,
    pub duree: bool,
    pub qr: bool,
}

impl Default for Modele {
    fn default() -> Self {
        Modele {
            papier: Papier::TroisColonnes,
            couleur: Couleur::Jaune,
            titre: String::new(),
            pied: String::new(),
            prix: true,
            duree: true,
            qr: false,
        }
    }
}

impl Modele {
    pub fn titre_pour(&self, r: &Routeur) -> String {
        match (self.titre.is_empty(), r.hotspot.is_empty()) {
            (false, _) => self.titre.clone(),
            (true, false) => r.hotspot.clone(),
            (true, true) => r.nom.clone(),
        }
    }

    pub fn pied_pour(&self, r: &Routeur) -> String {
        if !self.pied.is_empty() || r.dns.is_empty() {
            self.pied.clone()
        } else {
            format!("Connexion sur {}", r.dns)
        }
    }
}

/// Contenu du fichier de sauvegarde. Les ventes n'y sont pas : elles restent sur le routeur.
#[derive(Debug, Serialize, Deserialize)]
pub struct Sauvegarde {
    pub version: u32,
    pub preferences: Preferences,
    pub modele: Modele,
    pub routeurs: Vec<RouteurSauve>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RouteurSauve {
    #[serde(flatten)]
    pub routeur: Routeur,
    /// Copies des scripts des profils, et temps de connexion par profil.
    #[serde(default)]
    pub scripts: HashMap<String, String>,
    #[serde(default)]
    pub temps: HashMap<String, String>,
}

impl Sauvegarde {
    pub fn creer(base: &Base) -> Result<Sauvegarde> {
        let routeurs = base
            .routeurs()?
            .into_iter()
            .map(|routeur| {
                Ok(RouteurSauve {
                    scripts: base.scripts(routeur.id)?,
                    temps: base.temps(routeur.id)?,
                    routeur,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Sauvegarde {
            version: 1,
            preferences: base.preferences()?,
            modele: base.modele()?,
            routeurs,
        })
    }

    /// Ajoute les routeurs absents et met à jour ceux qui portent le même nom.
    /// Rien n'est supprimé, et rien n'est envoyé aux routeurs. Renvoie leur nombre.
    pub fn restaurer(self, base: &Base) -> Result<usize> {
        ensure!(self.version == 1, "cette sauvegarde vient d'une version plus récente");
        let connus = base.routeurs()?;
        let nombre = self.routeurs.len();
        for r in self.routeurs {
            ensure!(!r.routeur.nom.is_empty(), "un routeur de la sauvegarde n'a pas de nom");
            let existant = connus.iter().find(|c| c.nom == r.routeur.nom);
            let id = base.enregistrer_routeur(&Routeur {
                id: existant.map_or(0, |c| c.id),
                ..r.routeur
            })?;
            // Sur un routeur déjà connu, la copie locale est plus récente que la sauvegarde.
            if existant.is_none() {
                for (profil, script) in &r.scripts {
                    base.retenir_script(id, profil, script)?;
                }
                for (profil, temps) in &r.temps {
                    base.definir_temps(id, profil, temps)?;
                }
            }
        }
        base.definir_preferences(&self.preferences)?;
        base.definir_modele(&self.modele)?;
        Ok(nombre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sauvegarde_puis_restauration() {
        let base = Base::en_memoire().unwrap();
        let r = Routeur { nom: "Boutique".into(), hote: "10.0.0.1".into(), mot_de_passe: "secret".into(), ..Default::default() };
        let id = base.enregistrer_routeur(&r).unwrap();
        base.retenir_script(id, "*1", "script").unwrap();
        base.definir_preferences(&Preferences { seuil: 7, ..Default::default() }).unwrap();
        base.definir_modele(&Modele { couleur: Couleur::Bleu, ..Default::default() }).unwrap();
        let texte = serde_json::to_string(&Sauvegarde::creer(&base).unwrap()).unwrap();

        let neuve = Base::en_memoire().unwrap();
        for _ in 0..2 {
            // Restaurer deux fois ne crée pas de doublon.
            let s: Sauvegarde = serde_json::from_str(&texte).unwrap();
            assert_eq!(s.restaurer(&neuve).unwrap(), 1);
        }
        let routeurs = neuve.routeurs().unwrap();
        assert_eq!(routeurs.len(), 1);
        assert_eq!(routeurs[0].mot_de_passe, "secret");
        assert_eq!(neuve.scripts(routeurs[0].id).unwrap()["*1"], "script");
        assert_eq!(neuve.preferences().unwrap().seuil, 7);
        assert_eq!(neuve.modele().unwrap().couleur, Couleur::Bleu);
    }

    #[test]
    fn titre_et_pied_par_defaut() {
        let mut r = Routeur { nom: "Boutique".into(), ..Default::default() };
        let m = Modele::default();
        assert_eq!((m.titre_pour(&r), m.pied_pour(&r)), ("Boutique".into(), String::new()));
        r.hotspot = "WiFi du coin".into();
        r.dns = "coin.wifi".into();
        assert_eq!(m.titre_pour(&r), "WiFi du coin");
        assert_eq!(m.pied_pour(&r), "Connexion sur coin.wifi");
    }
}
