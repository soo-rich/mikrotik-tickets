//! Base de données locale (SQLite) : routeurs, forfaits et ventes.

use crate::preferences::{Modele, Preferences};
use anyhow::{Context, Result, anyhow};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

const SCHEMA: &str = "
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS reglages (cle TEXT PRIMARY KEY, valeur TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS routeurs (
    id INTEGER PRIMARY KEY,
    nom TEXT NOT NULL UNIQUE,
    hote TEXT NOT NULL,
    utilisateur TEXT NOT NULL,
    mot_de_passe TEXT NOT NULL,
    hotspot TEXT NOT NULL DEFAULT '',
    dns TEXT NOT NULL DEFAULT '',
    monnaie TEXT NOT NULL DEFAULT '',
    telephone TEXT NOT NULL DEFAULT ''
);
-- Copie des scripts on-login : le routeur met 30 s a renvoyer ce champ.
CREATE TABLE IF NOT EXISTS scripts (
    routeur_id INTEGER NOT NULL REFERENCES routeurs(id) ON DELETE CASCADE,
    profil_id TEXT NOT NULL,
    script TEXT NOT NULL,
    PRIMARY KEY (routeur_id, profil_id)
);
-- Temps de connexion applique par defaut a un forfait.
CREATE TABLE IF NOT EXISTS temps (
    routeur_id INTEGER NOT NULL REFERENCES routeurs(id) ON DELETE CASCADE,
    profil TEXT NOT NULL,
    temps TEXT NOT NULL,
    PRIMARY KEY (routeur_id, profil)
);
CREATE TABLE IF NOT EXISTS ventes (
    routeur_id INTEGER NOT NULL REFERENCES routeurs(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    heure TEXT NOT NULL,
    utilisateur TEXT NOT NULL,
    prix INTEGER NOT NULL,
    ip TEXT NOT NULL,
    mac TEXT NOT NULL,
    validite TEXT NOT NULL,
    profil TEXT NOT NULL,
    commentaire TEXT NOT NULL,
    UNIQUE (routeur_id, date, heure, utilisateur)
);
-- Ce que l'application a fait sur le routeur, pour le journal.
CREATE TABLE IF NOT EXISTS evenements (
    routeur_id INTEGER NOT NULL REFERENCES routeurs(id) ON DELETE CASCADE,
    moment TEXT NOT NULL,
    texte TEXT NOT NULL
);
";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Routeur {
    #[serde(skip)]
    pub id: i64,
    pub nom: String,
    pub hote: String,
    pub utilisateur: String,
    pub mot_de_passe: String,
    /// Nom du Wi-Fi imprimé sur les tickets.
    pub hotspot: String,
    /// Adresse de la page de connexion du hotspot.
    pub dns: String,
    pub telephone: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vente {
    /// Au format "2026-12-25", pour que l'ordre alphabétique soit l'ordre du temps.
    pub date: String,
    pub heure: String,
    pub utilisateur: String,
    pub prix: i64,
    pub ip: String,
    pub mac: String,
    pub validite: String,
    pub profil: String,
    pub commentaire: String,
}

/// Total d'un groupe de ventes (un jour, un mois ou un forfait).
#[derive(Debug, Clone, Default)]
pub struct Total {
    pub nom: String,
    pub nombre: i64,
    pub montant: i64,
}

pub struct Base {
    connexion: Mutex<Connection>,
}

impl Base {
    /// Linux : `~/.local/share/mikrotik-tickets/donnees.db`.
    /// Windows : `%LOCALAPPDATA%\mikrotik-tickets\donnees.db`.
    pub fn chemin_par_defaut() -> Result<PathBuf> {
        #[cfg(windows)]
        let dossier =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").context("variable LOCALAPPDATA absente")?);
        #[cfg(not(windows))]
        let dossier = match std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
            Some(dossier) => PathBuf::from(dossier),
            None => PathBuf::from(std::env::var_os("HOME").context("variable HOME absente")?)
                .join(".local/share"),
        };
        Ok(dossier.join("mikrotik-tickets").join("donnees.db"))
    }

    pub fn ouvrir(chemin: &Path) -> Result<Base> {
        if let Some(dossier) = chemin.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dossier)
                .with_context(|| format!("création de {}", dossier.display()))?;
        }
        // Le fichier contient les mots de passe des routeurs : lisible par toi seul.
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(chemin)
                .with_context(|| format!("ouverture de {}", chemin.display()))?;
            std::fs::set_permissions(chemin, std::fs::Permissions::from_mode(0o600))?;
        }
        Self::preparer(Connection::open(chemin)?)
    }

    pub fn en_memoire() -> Result<Base> {
        Self::preparer(Connection::open_in_memory()?)
    }

    fn preparer(connexion: Connection) -> Result<Base> {
        connexion.busy_timeout(std::time::Duration::from_secs(5))?;
        connexion.execute_batch(SCHEMA)?;
        Ok(Base { connexion: Mutex::new(connexion) })
    }

    fn sql(&self) -> MutexGuard<'_, Connection> {
        self.connexion.lock().unwrap_or_else(|e| e.into_inner())
    }

    // --- Réglages et mot de passe de l'application ---

    fn reglage(&self, cle: &str) -> Result<Option<String>> {
        Ok(self
            .sql()
            .query_row("SELECT valeur FROM reglages WHERE cle = ?1", [cle], |l| l.get(0))
            .optional()?)
    }

    fn regler(&self, cle: &str, valeur: &str) -> Result<()> {
        self.sql().execute(
            "INSERT INTO reglages VALUES (?1, ?2) ON CONFLICT(cle) DO UPDATE SET valeur = ?2",
            [cle, valeur],
        )?;
        Ok(())
    }

    /// Lit un réglage enregistré en JSON. Absent ou illisible : les valeurs par défaut.
    fn reglage_json<T: DeserializeOwned + Default>(&self, cle: &str) -> Result<T> {
        Ok(self.reglage(cle)?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub fn preferences(&self) -> Result<Preferences> {
        self.reglage_json("preferences")
    }

    pub fn definir_preferences(&self, p: &Preferences) -> Result<()> {
        self.regler("preferences", &serde_json::to_string(p)?)
    }

    pub fn modele(&self) -> Result<Modele> {
        self.reglage_json("modele")
    }

    pub fn definir_modele(&self, m: &Modele) -> Result<()> {
        self.regler("modele", &serde_json::to_string(m)?)
    }

    pub fn mot_de_passe_defini(&self) -> Result<bool> {
        Ok(self.reglage("mot_de_passe")?.is_some())
    }

    /// Seule l'empreinte est enregistrée, jamais le mot de passe.
    pub fn definir_mot_de_passe(&self, mot_de_passe: &str) -> Result<()> {
        let empreinte = Argon2::default()
            .hash_password(mot_de_passe.as_bytes())
            .map_err(|e| anyhow!("empreinte du mot de passe : {e}"))?
            .to_string();
        self.regler("mot_de_passe", &empreinte)
    }

    pub fn verifier_mot_de_passe(&self, mot_de_passe: &str) -> Result<bool> {
        let Some(empreinte) = self.reglage("mot_de_passe")? else {
            return Ok(false);
        };
        let empreinte =
            PasswordHash::new(&empreinte).map_err(|e| anyhow!("empreinte illisible : {e}"))?;
        Ok(Argon2::default()
            .verify_password(mot_de_passe.as_bytes(), &empreinte)
            .is_ok())
    }

    /// L'application accepte-t-elle les autres appareils du réseau ?
    pub fn acces_telephone(&self) -> Result<bool> {
        Ok(self.reglage("telephone")?.as_deref() == Some("oui"))
    }

    pub fn definir_acces_telephone(&self, actif: bool) -> Result<()> {
        self.regler("telephone", if actif { "oui" } else { "non" })
    }

    // --- Routeurs ---

    pub fn routeurs(&self) -> Result<Vec<Routeur>> {
        let sql = self.sql();
        let mut requete = sql.prepare("SELECT * FROM routeurs ORDER BY nom")?;
        let lignes = requete.query_map([], lire_routeur)?;
        Ok(lignes.collect::<Result<_, _>>()?)
    }

    pub fn routeur(&self, id: i64) -> Result<Option<Routeur>> {
        Ok(self
            .sql()
            .query_row("SELECT * FROM routeurs WHERE id = ?1", [id], lire_routeur)
            .optional()?)
    }

    /// Ajoute le routeur si `id` vaut 0, le modifie sinon. Renvoie son identifiant.
    pub fn enregistrer_routeur(&self, r: &Routeur) -> Result<i64> {
        let sql = self.sql();
        if r.id == 0 {
            sql.execute(
                "INSERT INTO routeurs (nom, hote, utilisateur, mot_de_passe, hotspot, dns, telephone)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![r.nom, r.hote, r.utilisateur, r.mot_de_passe, r.hotspot, r.dns, r.telephone],
            )?;
            return Ok(sql.last_insert_rowid());
        }
        sql.execute(
            "UPDATE routeurs SET nom = ?2, hote = ?3, utilisateur = ?4, mot_de_passe = ?5,
                    hotspot = ?6, dns = ?7, telephone = ?8 WHERE id = ?1",
            params![r.id, r.nom, r.hote, r.utilisateur, r.mot_de_passe, r.hotspot, r.dns, r.telephone],
        )?;
        Ok(r.id)
    }

    /// Supprime le routeur de l'application, avec ses ventes archivées.
    pub fn supprimer_routeur(&self, id: i64) -> Result<()> {
        self.sql().execute("DELETE FROM routeurs WHERE id = ?1", [id])?;
        Ok(())
    }

    // --- Forfaits ---

    pub fn scripts(&self, routeur: i64) -> Result<HashMap<String, String>> {
        self.dictionnaire("SELECT profil_id, script FROM scripts WHERE routeur_id = ?1", routeur)
    }

    pub fn retenir_script(&self, routeur: i64, profil_id: &str, script: &str) -> Result<()> {
        self.sql().execute(
            "INSERT INTO scripts VALUES (?1, ?2, ?3)
             ON CONFLICT(routeur_id, profil_id) DO UPDATE SET script = ?3",
            params![routeur, profil_id, script],
        )?;
        Ok(())
    }

    pub fn oublier_script(&self, routeur: i64, profil_id: &str) -> Result<()> {
        self.sql().execute(
            "DELETE FROM scripts WHERE routeur_id = ?1 AND profil_id = ?2",
            params![routeur, profil_id],
        )?;
        Ok(())
    }

    /// Temps de connexion par défaut, par nom de forfait.
    pub fn temps(&self, routeur: i64) -> Result<HashMap<String, String>> {
        self.dictionnaire("SELECT profil, temps FROM temps WHERE routeur_id = ?1", routeur)
    }

    pub fn definir_temps(&self, routeur: i64, profil: &str, temps: &str) -> Result<()> {
        if temps.is_empty() {
            self.sql().execute(
                "DELETE FROM temps WHERE routeur_id = ?1 AND profil = ?2",
                params![routeur, profil],
            )?;
        } else {
            self.sql().execute(
                "INSERT INTO temps VALUES (?1, ?2, ?3)
                 ON CONFLICT(routeur_id, profil) DO UPDATE SET temps = ?3",
                params![routeur, profil, temps],
            )?;
        }
        Ok(())
    }

    fn dictionnaire(&self, requete: &str, routeur: i64) -> Result<HashMap<String, String>> {
        let sql = self.sql();
        let mut requete = sql.prepare(requete)?;
        let lignes = requete.query_map([routeur], |l| Ok((l.get(0)?, l.get(1)?)))?;
        Ok(lignes.collect::<Result<_, _>>()?)
    }

    // --- Ventes ---

    /// Ajoute les ventes encore inconnues. Renvoie le nombre d'ajouts.
    pub fn ajouter_ventes(&self, routeur: i64, ventes: &[Vente]) -> Result<usize> {
        let mut sql = self.sql();
        // Une transaction : tout est enregistré, ou rien.
        let transaction = sql.transaction()?;
        let mut ajouts = 0;
        {
            let mut requete = transaction.prepare(
                "INSERT OR IGNORE INTO ventes VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for v in ventes {
                ajouts += requete.execute(params![
                    routeur, v.date, v.heure, v.utilisateur, v.prix, v.ip, v.mac, v.validite,
                    v.profil, v.commentaire
                ])?;
            }
        }
        transaction.commit()?;
        Ok(ajouts)
    }

    /// Ventes du jour `debut` au jour `fin` compris ("2026-12-25"), la plus récente d'abord.
    pub fn ventes(&self, routeur: i64, debut: &str, fin: &str) -> Result<Vec<Vente>> {
        let sql = self.sql();
        let mut requete = sql.prepare(
            "SELECT date, heure, utilisateur, prix, ip, mac, validite, profil, commentaire
             FROM ventes WHERE routeur_id = ?1 AND date BETWEEN ?2 AND ?3
             ORDER BY date DESC, heure DESC",
        )?;
        let lignes = requete.query_map(params![routeur, debut, fin], |l| {
            Ok(Vente {
                date: l.get(0)?,
                heure: l.get(1)?,
                utilisateur: l.get(2)?,
                prix: l.get(3)?,
                ip: l.get(4)?,
                mac: l.get(5)?,
                validite: l.get(6)?,
                profil: l.get(7)?,
                commentaire: l.get(8)?,
            })
        })?;
        Ok(lignes.collect::<Result<_, _>>()?)
    }

    /// Total des ventes dont la date commence par `periode` : "2026-12" ou "2026-12-25".
    pub fn total(&self, routeur: i64, periode: &str) -> Result<Total> {
        Ok(self.sql().query_row(
            "SELECT ?2, count(*), coalesce(sum(prix), 0) FROM ventes
             WHERE routeur_id = ?1 AND substr(date, 1, length(?2)) = ?2",
            params![routeur, periode],
            lire_total,
        )?)
    }

    /// Totaux par mois ("2026-12"), du plus récent au plus ancien.
    pub fn totaux_par_mois(&self, routeur: i64) -> Result<Vec<Total>> {
        let sql = self.sql();
        let mut requete = sql.prepare(
            "SELECT substr(date, 1, 7) AS mois, count(*), sum(prix) FROM ventes
             WHERE routeur_id = ?1 GROUP BY mois ORDER BY mois DESC",
        )?;
        let lignes = requete.query_map([routeur], lire_total)?;
        Ok(lignes.collect::<Result<_, _>>()?)
    }

    // --- Journal de l'application ---

    pub fn noter(&self, routeur: i64, texte: &str) -> Result<()> {
        let moment = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        self.sql().execute(
            "INSERT INTO evenements VALUES (?1, ?2, ?3)",
            params![routeur, moment, texte],
        )?;
        Ok(())
    }

    /// Les 300 derniers événements : (moment, texte), le plus récent d'abord.
    pub fn evenements(&self, routeur: i64) -> Result<Vec<(String, String)>> {
        let sql = self.sql();
        let mut requete = sql.prepare(
            "SELECT moment, texte FROM evenements WHERE routeur_id = ?1
             ORDER BY moment DESC, rowid DESC LIMIT 300",
        )?;
        let lignes = requete.query_map([routeur], |l| Ok((l.get(0)?, l.get(1)?)))?;
        Ok(lignes.collect::<Result<_, _>>()?)
    }

    pub fn derniere_synchro(&self, routeur: i64) -> Result<Option<chrono::DateTime<chrono::Local>>> {
        Ok(self
            .reglage(&format!("synchro_{routeur}"))?
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
            .map(|d| d.with_timezone(&chrono::Local)))
    }

    pub fn noter_synchro(&self, routeur: i64) -> Result<()> {
        self.regler(&format!("synchro_{routeur}"), &chrono::Local::now().to_rfc3339())
    }
}

fn lire_total(l: &Row) -> rusqlite::Result<Total> {
    Ok(Total { nom: l.get(0)?, nombre: l.get(1)?, montant: l.get(2)? })
}

fn lire_routeur(l: &Row) -> rusqlite::Result<Routeur> {
    Ok(Routeur {
        id: l.get("id")?,
        nom: l.get("nom")?,
        hote: l.get("hote")?,
        utilisateur: l.get("utilisateur")?,
        mot_de_passe: l.get("mot_de_passe")?,
        hotspot: l.get("hotspot")?,
        dns: l.get("dns")?,
        telephone: l.get("telephone")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vente(date: &str, utilisateur: &str, prix: i64) -> Vente {
        Vente {
            date: date.into(),
            heure: "10:00:00".into(),
            utilisateur: utilisateur.into(),
            prix,
            ip: String::new(),
            mac: String::new(),
            validite: "1d".into(),
            profil: "24h".into(),
            commentaire: String::new(),
        }
    }

    #[test]
    fn mot_de_passe() {
        let base = Base::en_memoire().unwrap();
        assert!(!base.mot_de_passe_defini().unwrap());
        assert!(!base.verifier_mot_de_passe("").unwrap());
        base.definir_mot_de_passe("secret").unwrap();
        assert!(base.verifier_mot_de_passe("secret").unwrap());
        assert!(!base.verifier_mot_de_passe("Secret").unwrap());
    }

    #[test]
    fn ventes_sans_doublon_et_totaux() {
        let base = Base::en_memoire().unwrap();
        let r = Routeur { nom: "a".into(), ..Default::default() };
        let id = base.enregistrer_routeur(&r).unwrap();
        let ventes = [
            vente("2026-11-30", "a", 100),
            vente("2026-12-01", "b", 200),
            vente("2026-12-02", "c", 500),
        ];
        assert_eq!(base.ajouter_ventes(id, &ventes).unwrap(), 3);
        assert_eq!(base.ajouter_ventes(id, &ventes).unwrap(), 0);
        let total = base.total(id, "2026-12").unwrap();
        assert_eq!((total.nombre, total.montant), (2, 700));
        assert_eq!(base.ventes(id, "2026-12-01", "2026-12-02").unwrap().len(), 2);
        assert_eq!(base.totaux_par_mois(id).unwrap()[0].nom, "2026-12");

        base.noter(id, "essai").unwrap();
        assert_eq!(base.evenements(id).unwrap()[0].1, "essai");

        base.supprimer_routeur(id).unwrap();
        assert!(base.evenements(id).unwrap().is_empty());
        assert_eq!(base.total(id, "").unwrap().nombre, 0);
    }
}
