//! Génération des codes aléatoires des tickets.

use rand::seq::IndexedRandom;

// Les caractères faciles à confondre (0/O, 1/l/I...) sont volontairement absents.
const CHIFFRES: &str = "23456789";
const MINUSCULES: &str = "abcdefghijkmnprstuvwxyz";
const MAJUSCULES: &str = "ABCDEFGHJKLMNPRSTUVWXYZ";

/// Les familles de caractères proposées dans le formulaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Lettres minuscules, puis quelques chiffres : `abc42`
    MinusculesChiffres,
    /// Lettres majuscules, puis quelques chiffres : `ABC42`
    MajusculesChiffres,
    /// Chiffres seulement : `48273`
    Chiffres,
    /// Minuscules et chiffres mélangés : `a4c7k`
    MelangeMinuscules,
    /// Majuscules et chiffres mélangés : `A4C7K`
    MelangeMajuscules,
}

impl Style {
    pub const TOUS: [Style; 5] = [
        Style::MinusculesChiffres,
        Style::MajusculesChiffres,
        Style::Chiffres,
        Style::MelangeMinuscules,
        Style::MelangeMajuscules,
    ];

    /// Identifiant utilisé dans les formulaires.
    pub fn cle(self) -> &'static str {
        match self {
            Style::MinusculesChiffres => "minuscules",
            Style::MajusculesChiffres => "majuscules",
            Style::Chiffres => "chiffres",
            Style::MelangeMinuscules => "melange-min",
            Style::MelangeMajuscules => "melange-maj",
        }
    }

    pub fn exemple(self) -> &'static str {
        match self {
            Style::MinusculesChiffres => "abc42 (lettres puis chiffres)",
            Style::MajusculesChiffres => "ABC42 (majuscules puis chiffres)",
            Style::Chiffres => "48273 (chiffres seulement)",
            Style::MelangeMinuscules => "a4c7k (mélangé)",
            Style::MelangeMajuscules => "A4C7K (mélangé, majuscules)",
        }
    }

    pub fn depuis_cle(cle: &str) -> Option<Style> {
        Style::TOUS.into_iter().find(|s| s.cle() == cle)
    }
}

/// Tire `longueur` caractères au hasard dans `alphabet`.
fn tirer(alphabet: &str, longueur: usize) -> String {
    let lettres: Vec<char> = alphabet.chars().collect();
    // `rand::rng()` est un générateur sûr : les codes ne sont pas prévisibles.
    let mut hasard = rand::rng();
    (0..longueur)
        .filter_map(|_| lettres.choose(&mut hasard))
        .collect()
}

/// Crée un code de `longueur` caractères, sans le préfixe.
pub fn generer(style: Style, longueur: usize) -> String {
    // Même répartition que Mikhmon : 5 caractères = 3 lettres + 2 chiffres.
    let nb_chiffres = (longueur / 2).max(1);
    let nb_lettres = longueur.saturating_sub(nb_chiffres);
    match style {
        Style::MinusculesChiffres => tirer(MINUSCULES, nb_lettres) + &tirer(CHIFFRES, nb_chiffres),
        Style::MajusculesChiffres => tirer(MAJUSCULES, nb_lettres) + &tirer(CHIFFRES, nb_chiffres),
        Style::Chiffres => tirer(CHIFFRES, longueur),
        Style::MelangeMinuscules => tirer(&format!("{CHIFFRES}{MINUSCULES}"), longueur),
        Style::MelangeMajuscules => tirer(&format!("{CHIFFRES}{MAJUSCULES}"), longueur),
    }
}

/// Mot de passe d'un compte « utilisateur + mot de passe » : des chiffres.
pub fn mot_de_passe(longueur: usize) -> String {
    tirer(CHIFFRES, longueur)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respecte_la_longueur() {
        for style in Style::TOUS {
            for longueur in 3..=12 {
                assert_eq!(generer(style, longueur).chars().count(), longueur, "{style:?}");
            }
        }
    }

    #[test]
    fn lettres_puis_chiffres() {
        let code = generer(Style::MinusculesChiffres, 5);
        assert!(code[..3].chars().all(|c| c.is_ascii_lowercase()), "{code}");
        assert!(code[3..].chars().all(|c| c.is_ascii_digit()), "{code}");
    }

    #[test]
    fn aucun_caractere_ambigu() {
        for _ in 0..200 {
            for style in Style::TOUS {
                let code = generer(style, 12);
                assert!(!code.contains(['0', '1', 'l', 'I', 'O', 'o']), "{code}");
            }
        }
    }

    #[test]
    fn cle_aller_retour() {
        for style in Style::TOUS {
            assert_eq!(Style::depuis_cle(style.cle()), Some(style));
        }
        assert_eq!(Style::depuis_cle("inconnu"), None);
    }
}
