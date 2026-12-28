//! Reprise des réglages et des ventes de Mikhmon.

use crate::{
    base::{Base, Routeur, Vente},
    duree,
};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::path::Path;

/// Un élément utile d'un fichier de données PHP.
#[derive(Debug, PartialEq)]
enum Jeton {
    Texte(String),
    Fleche,
    Ouvre,
    Ferme,
}

/// Découpe un fichier PHP sans jamais l'exécuter.
fn jetons(php: &str) -> Vec<Jeton> {
    let mut resultat = Vec::new();
    let mut lettres = php.chars().peekable();
    while let Some(c) = lettres.next() {
        match c {
            '\'' => {
                let mut texte = String::new();
                while let Some(c) = lettres.next() {
                    match c {
                        '\'' => break,
                        // En PHP, seuls \' et \\ sont spéciaux entre apostrophes.
                        '\\' if matches!(lettres.peek(), Some('\'' | '\\')) => {
                            texte.extend(lettres.next());
                        }
                        c => texte.push(c),
                    }
                }
                resultat.push(Jeton::Texte(texte));
            }
            '/' if lettres.peek() == Some(&'/') => {
                // Commentaire : il peut contenir une apostrophe, on l'ignore.
                for c in lettres.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '=' if lettres.peek() == Some(&'>') => {
                lettres.next();
                resultat.push(Jeton::Fleche);
            }
            '(' => resultat.push(Jeton::Ouvre),
            ')' => resultat.push(Jeton::Ferme),
            _ => {}
        }
    }
    resultat
}

/// Lit `config/onlogin.php` : (nom du routeur, identifiant du profil, script).
pub fn lire_onlogin(php: &str) -> Vec<(String, String, String)> {
    let mut resultat = Vec::new();
    let mut routeur = String::new();
    let jetons = jetons(php);
    for (i, jeton) in jetons.iter().enumerate() {
        if let (Jeton::Texte(cle), Some(Jeton::Fleche)) = (jeton, jetons.get(i + 1)) {
            match jetons.get(i + 2) {
                Some(Jeton::Ouvre) => routeur = cle.clone(),
                Some(Jeton::Texte(script)) => {
                    resultat.push((routeur.clone(), cle.clone(), script.clone()));
                }
                _ => {}
            }
        }
    }
    resultat
}

/// Lit `config/forfaits.php` : (profil, temps de connexion).
fn lire_forfaits(php: &str) -> Vec<(String, String)> {
    lire_onlogin(php).into_iter().map(|(_, profil, temps)| (profil, temps)).collect()
}

/// Déchiffre un mot de passe enregistré par Mikhmon (un simple décalage avec la clé "128").
fn dechiffrer(code: &str) -> Result<String> {
    let octets = STANDARD.decode(code.trim()).context("mot de passe illisible")?;
    let clair = octets
        .iter()
        .zip(b"812".iter().cycle())
        .map(|(octet, cle)| octet.wrapping_sub(*cle))
        .collect();
    Ok(String::from_utf8(clair)?)
}

/// Lit les routeurs de `config/config.php`.
fn lire_routeurs(php: &str) -> Result<Vec<Routeur>> {
    let mut routeurs = Vec::new();
    for ligne in php.lines().filter(|l| l.trim_start().starts_with("$data['")) {
        let textes: Vec<String> = jetons(ligne)
            .into_iter()
            .filter_map(|j| match j {
                Jeton::Texte(t) => Some(t),
                _ => None,
            })
            .collect();
        let Some(nom) = textes.first().filter(|n| *n != "mikhmon") else {
            continue; // le compte d'administration de Mikhmon
        };
        // Chaque valeur est écrite nom + séparateur + valeur.
        let valeur = |separateur: &str| {
            let debut = format!("{nom}{separateur}");
            textes.iter().find_map(|t| t.strip_prefix(&debut)).unwrap_or("").to_string()
        };
        routeurs.push(Routeur {
            id: 0,
            nom: nom.clone(),
            hote: valeur("!"),
            utilisateur: valeur("@|@"),
            mot_de_passe: dechiffrer(&valeur("#|#"))
                .with_context(|| format!("routeur {nom}"))?,
            hotspot: valeur("%"),
            dns: valeur("^"),
            monnaie: valeur("&"),
            telephone: valeur("*"),
        });
    }
    Ok(routeurs)
}

/// Lit un export des ventes : date;heure;utilisateur;prix;ip;mac;validite;profil;commentaire
fn lire_ventes(csv: &str) -> Result<Vec<Vente>> {
    let mut ventes = Vec::new();
    for (i, ligne) in csv.trim_start_matches('\u{feff}').lines().enumerate().skip(1) {
        if ligne.trim().is_empty() {
            continue;
        }
        let c: Vec<&str> = ligne.splitn(9, ';').collect();
        let vente = (|| {
            Some(Vente {
                date: duree::lire_date(c.first()?)?.to_string(),
                heure: c.get(1)?.to_string(),
                utilisateur: c.get(2)?.to_string(),
                prix: c.get(3)?.trim().parse().ok()?,
                ip: c.get(4)?.to_string(),
                mac: c.get(5)?.to_string(),
                validite: c.get(6)?.to_string(),
                profil: c.get(7)?.to_string(),
                commentaire: c.get(8)?.to_string(),
            })
        })();
        ventes.push(vente.with_context(|| format!("ligne {} illisible : {ligne}", i + 1))?);
    }
    Ok(ventes)
}

/// Importe un dossier `mikhmon`. Peut être relancé : les routeurs du même nom sont mis à jour.
pub fn importer_mikhmon(base: &Base, dossier: &Path) -> Result<Vec<String>> {
    let config = dossier.join("config");
    let texte = std::fs::read_to_string(config.join("config.php"))
        .with_context(|| format!("{} n'est pas un dossier Mikhmon", dossier.display()))?;
    // Ces deux fichiers sont propres à ta version : leur absence n'est pas une erreur.
    let onlogin = std::fs::read_to_string(config.join("onlogin.php")).unwrap_or_default();
    let forfaits = std::fs::read_to_string(config.join("forfaits.php")).unwrap_or_default();
    let (onlogin, forfaits) = (lire_onlogin(&onlogin), lire_forfaits(&forfaits));

    let existants = base.routeurs()?;
    let mut noms = Vec::new();
    for mut routeur in lire_routeurs(&texte)? {
        if let Some(existant) = existants.iter().find(|r| r.nom == routeur.nom) {
            routeur.id = existant.id;
        }
        let id = base.enregistrer_routeur(&routeur)?;
        for (_, profil, script) in onlogin.iter().filter(|(nom, ..)| *nom == routeur.nom) {
            base.retenir_script(id, profil, script)?;
        }
        for (profil, temps) in &forfaits {
            base.definir_temps(id, profil, temps)?;
        }
        noms.push(routeur.nom);
    }
    Ok(noms)
}

/// Importe un export CSV. Renvoie (ventes lues, ventes ajoutées).
pub fn importer_ventes(base: &Base, fichier: &Path, routeur: &str) -> Result<(usize, usize)> {
    let Some(routeur) = base.routeurs()?.into_iter().find(|r| r.nom == routeur) else {
        bail!("aucun routeur ne s'appelle « {routeur} »");
    };
    let texte = std::fs::read_to_string(fichier)
        .with_context(|| format!("lecture de {}", fichier.display()))?;
    let ventes = lire_ventes(&texte)?;
    Ok((ventes.len(), base.ajouter_ventes(routeur.id, &ventes)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routeur_mikhmon() {
        let php = "<?php\n$data['mikhmon'] = array ('1'=>'mikhmon<|<mikhmon','mikhmon>|>aWNlbA==');\n\
            $data['Test'] = array ('1'=>'Test!10.0.0.1','Test@|@admin','Test#|#aWNlbA==','Test%Mon WIFI',\
            'Test^wifi.net','Test&Fcfa','Test*90 00','Test(','Test)','Test=30','Test@!@enable','Test#!#');";
        let r = lire_routeurs(php).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].hote, "10.0.0.1");
        assert_eq!(r[0].utilisateur, "admin");
        assert_eq!(r[0].mot_de_passe, "1234");
        assert_eq!((r[0].hotspot.as_str(), r[0].dns.as_str()), ("Mon WIFI", "wifi.net"));
    }

    #[test]
    fn forfaits() {
        let php = "<?php\n// Temps d'usage\nreturn array(\n '1h' => '1h',\n '24h' => '1d',\n);";
        let attendu = [("1h", "1h"), ("24h", "1d")].map(|(a, b)| (a.to_string(), b.to_string()));
        assert_eq!(lire_forfaits(php), attendu);
    }

    #[test]
    fn ventes_csv() {
        let csv = "\u{feff}date;heure;utilisateur;prix;ip;mac;validite;profil;commentaire\n\
            oct/17/2022;17:04:06;mas;100;192.168.88.251;FC:87;1h;1heure;up-391-\n";
        let v = lire_ventes(csv).unwrap();
        assert_eq!((v[0].date.as_str(), v[0].prix), ("2022-10-17", 100));
        assert!(lire_ventes("entete\nn'importe quoi").is_err());
    }
}
