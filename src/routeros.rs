//! Client de l'API RouterOS (port 8728).
//!
//! Le protocole échange des « phrases ». Une phrase est une suite de « mots », terminée
//! par un mot vide. Chaque mot est précédé de sa longueur, codée sur 1 à 5 octets.

use std::{collections::HashMap, fmt, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

const PORT: u16 = 8728;
const DELAI_CONNEXION: Duration = Duration::from_secs(8);
/// Silence maximal du routeur. Large, car lire un script `on-login` prend environ 30 s.
const DELAI_LECTURE: Duration = Duration::from_secs(60);
const TAILLE_MAX: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum Erreur {
    /// Routeur injoignable.
    Injoignable(String),
    /// Nom ou mot de passe du routeur refusé.
    Identifiants(String),
    /// La connexion s'est arrêtée au milieu d'une réponse.
    Coupure(String),
    /// Le routeur a répondu, mais refuse la commande.
    Refus(String),
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erreur::Injoignable(d) => write!(f, "Routeur injoignable : {d}"),
            Erreur::Identifiants(d) => write!(f, "Le routeur refuse la connexion : {d}"),
            Erreur::Coupure(d) => write!(f, "Réponse du routeur interrompue : {d}"),
            Erreur::Refus(d) => write!(f, "Le routeur a refusé : {d}"),
        }
    }
}

impl std::error::Error for Erreur {}

pub type Resultat<T> = Result<T, Erreur>;

/// Une ligne de réponse : nom du champ → valeur.
#[derive(Debug, Default, Clone)]
pub struct Ligne(HashMap<String, String>);

impl Ligne {
    /// Valeur du champ, ou texte vide s'il est absent.
    pub fn champ(&self, nom: &str) -> &str {
        self.0.get(nom).map_or("", String::as_str)
    }
}

#[derive(Debug, Default)]
pub struct Reponse {
    pub lignes: Vec<Ligne>,
    /// Valeur unique renvoyée par certaines commandes (`add`, `count-only`).
    pub retour: Option<String>,
}

/// Une commande en construction.
///
/// ```
/// use mikrotik_tickets::routeros::Commande;
/// let c = Commande::new("/ip/hotspot/user/print").filtre("profile", "24h").champs(".id,name");
/// assert_eq!(c.mots().len(), 3);
/// ```
#[derive(Debug, Clone)]
pub struct Commande(Vec<String>);

impl Commande {
    pub fn new(chemin: &str) -> Self {
        Commande(vec![chemin.to_string()])
    }

    /// Ajoute `=nom=valeur`.
    pub fn attribut(mut self, nom: &str, valeur: &str) -> Self {
        self.0.push(format!("={nom}={valeur}"));
        self
    }

    /// Ne garde que les lignes dont `nom` vaut `valeur`.
    pub fn filtre(mut self, nom: &str, valeur: &str) -> Self {
        self.0.push(format!("?{nom}={valeur}"));
        self
    }

    /// Limite la réponse à certains champs.
    pub fn champs(self, liste: &str) -> Self {
        self.attribut(".proplist", liste)
    }

    pub fn mots(&self) -> &[String] {
        &self.0
    }
}

/// Code la longueur d'un mot.
pub fn coder_longueur(n: usize) -> Vec<u8> {
    let o = (n as u32).to_be_bytes();
    match n {
        0..=0x7F => vec![o[3]],
        0x80..=0x3FFF => vec![o[2] | 0x80, o[3]],
        0x4000..=0x1F_FFFF => vec![o[1] | 0xC0, o[2], o[3]],
        0x20_0000..=0xFFF_FFFF => vec![o[0] | 0xE0, o[1], o[2], o[3]],
        _ => vec![0xF0, o[0], o[1], o[2], o[3]],
    }
}

pub fn coder_phrase(mots: &[String]) -> Vec<u8> {
    let mut octets = Vec::new();
    for mot in mots {
        octets.extend(coder_longueur(mot.len()));
        octets.extend(mot.as_bytes());
    }
    octets.push(0); // mot vide : fin de la phrase
    octets
}

/// Lit un mot. Un texte vide marque la fin d'une phrase.
pub async fn lire_mot<R: AsyncRead + Unpin>(flux: &mut R) -> std::io::Result<String> {
    let premier = flux.read_u8().await?;
    // Les bits de poids fort du premier octet indiquent combien d'octets suivent.
    let (debut, suite) = match premier {
        0x00..=0x7F => (premier, 0),
        0x80..=0xBF => (premier & 0x3F, 1),
        0xC0..=0xDF => (premier & 0x1F, 2),
        0xE0..=0xEF => (premier & 0x0F, 3),
        _ => (0, 4),
    };
    let mut longueur = debut as usize;
    for _ in 0..suite {
        longueur = (longueur << 8) | flux.read_u8().await? as usize;
    }
    if longueur > TAILLE_MAX {
        return Err(std::io::Error::other("mot trop long"));
    }
    let mut octets = vec![0; longueur];
    flux.read_exact(&mut octets).await?;
    // Winbox peut écrire les accents en Latin-1 plutôt qu'en UTF-8.
    Ok(String::from_utf8(octets)
        .unwrap_or_else(|e| e.into_bytes().iter().map(|&o| o as char).collect()))
}

pub async fn lire_phrase<R: AsyncRead + Unpin>(flux: &mut R) -> std::io::Result<Vec<String>> {
    let mut mots = Vec::new();
    loop {
        let mot = lire_mot(flux).await?;
        if mot.is_empty() {
            return Ok(mots);
        }
        mots.push(mot);
    }
}

pub struct Client {
    flux: BufReader<TcpStream>,
}

impl Client {
    /// Ouvre une connexion et s'identifie. `hote` accepte "192.168.88.1" ou "192.168.88.1:8728".
    pub async fn connecter(hote: &str, utilisateur: &str, mot_de_passe: &str) -> Resultat<Client> {
        let adresse = if hote.contains(':') {
            hote.to_string()
        } else {
            format!("{hote}:{PORT}")
        };
        let flux = timeout(DELAI_CONNEXION, TcpStream::connect(&adresse))
            .await
            .map_err(|_| Erreur::Injoignable(format!("{adresse} ne répond pas")))?
            .map_err(|e| Erreur::Injoignable(format!("{adresse} ({e})")))?;
        let _ = flux.set_nodelay(true);
        let mut client = Client { flux: BufReader::new(flux) };
        let commande = Commande::new("/login")
            .attribut("name", utilisateur)
            .attribut("password", mot_de_passe);
        match client.executer(commande).await {
            // Avant la version 6.43, le routeur renvoie un défi au lieu d'accepter.
            Ok(Reponse { retour: Some(_), .. }) => Err(Erreur::Identifiants(
                "RouterOS trop ancien, version 6.43 minimum".into(),
            )),
            Ok(_) => Ok(client),
            Err(Erreur::Refus(d)) => Err(Erreur::Identifiants(d)),
            Err(e) => Err(e),
        }
    }

    /// Envoie une commande et attend toute la réponse.
    pub async fn executer(&mut self, commande: Commande) -> Resultat<Reponse> {
        let coupure = |e: std::io::Error| Erreur::Coupure(e.to_string());
        self.flux
            .get_mut()
            .write_all(&coder_phrase(commande.mots()))
            .await
            .map_err(coupure)?;

        let mut reponse = Reponse::default();
        let mut refus: Option<String> = None;
        loop {
            let phrase = timeout(DELAI_LECTURE, lire_phrase(&mut self.flux))
                .await
                .map_err(|_| Erreur::Coupure("le routeur ne répond plus".into()))?
                .map_err(coupure)?;
            let Some((genre, mots)) = phrase.split_first() else {
                continue;
            };
            let ligne = analyser(mots);
            match genre.as_str() {
                "!re" => reponse.lignes.push(ligne),
                "!trap" => {
                    refus.get_or_insert(ligne.champ("message").to_string());
                }
                "!fatal" => return Err(Erreur::Coupure(mots.join(" "))),
                "!done" => {
                    reponse.retour = ligne.0.get("ret").cloned();
                    break;
                }
                _ => {} // "!empty" : aucune ligne, le "!done" suit
            }
        }
        match refus {
            Some(message) => Err(Erreur::Refus(message)),
            None => Ok(reponse),
        }
    }

    /// Raccourci pour les commandes qui renvoient des lignes.
    pub async fn lignes(&mut self, commande: Commande) -> Resultat<Vec<Ligne>> {
        Ok(self.executer(commande).await?.lignes)
    }
}

/// Transforme les mots `=nom=valeur` en `Ligne`. La valeur peut contenir des `=`.
fn analyser(mots: &[String]) -> Ligne {
    Ligne(
        mots.iter()
            .filter_map(|mot| mot.strip_prefix('=')?.split_once('='))
            .map(|(nom, valeur)| (nom.to_string(), valeur.to_string()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn longueurs_aller_retour() {
        for n in [1, 0x7F, 0x80, 0x3FFF, 0x4000, 0x1F_FFFF, 0x20_0000] {
            let mot = "a".repeat(n);
            let octets = coder_phrase(&[mot]);
            let lu = lire_phrase(&mut octets.as_slice()).await.unwrap();
            assert_eq!(lu[0].len(), n);
        }
    }

    #[tokio::test]
    async fn mot_coupe() {
        let octets = [5, b'a', b'b'];
        assert!(lire_mot(&mut octets.as_slice()).await.is_err());
    }

    #[tokio::test]
    async fn accents_latin1() {
        let octets = [4, b'c', b'a', b'f', 0xE9];
        assert_eq!(lire_mot(&mut octets.as_slice()).await.unwrap(), "café");
    }

    #[test]
    fn valeur_avec_egal() {
        let ligne = analyser(&["=comment=a=b".into(), "=vide=".into()]);
        assert_eq!(ligne.champ("comment"), "a=b");
        assert_eq!(ligne.champ("vide"), "");
        assert_eq!(ligne.champ("absent"), "");
    }
}
