//! Opérations sur le hotspot : tickets, comptes, forfaits, ventes.

use crate::{
    base::{Routeur, Vente},
    codes::{self, Style},
    duree,
    routeros::{Client, Commande, Erreur, Ligne, Resultat},
    scripts,
};
use chrono::{Local, NaiveDateTime};
use std::collections::BTreeMap;

const UTILISATEURS: &str = "/ip/hotspot/user";
const PROFILS: &str = "/ip/hotspot/user/profile";
const ACTIFS: &str = "/ip/hotspot/active";

const CHAMPS_LISTE: &str = ".id,name,password,server,profile,mac-address,uptime,bytes-in,bytes-out,comment,limit-uptime,limit-bytes-total,disabled";
/// Tous les champs d'un profil sauf `on-login`, très lent à lire.
const CHAMPS_PROFIL: &str = ".id,name,default,address-pool,shared-users,rate-limit,parent-queue";

pub async fn connecter(r: &Routeur) -> Resultat<Client> {
    Client::connecter(&r.hote, &r.utilisateur, &r.mot_de_passe).await
}

// --- Comptes ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    /// Jamais utilisé.
    Neuf,
    EnCours,
    /// Date dépassée, bloqué par le moniteur, ou temps de connexion épuisé.
    Expire,
    Desactive,
}

impl Etat {
    pub fn cle(self) -> &'static str {
        match self {
            Etat::Neuf => "neuf",
            Etat::EnCours => "encours",
            Etat::Expire => "expire",
            Etat::Desactive => "desactive",
        }
    }

    pub fn texte(self) -> &'static str {
        match self {
            Etat::Neuf => "Disponible",
            Etat::EnCours => "En cours",
            Etat::Expire => "Expiré",
            Etat::Desactive => "Désactivé",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Utilisateur {
    pub id: String,
    pub nom: String,
    pub mot_de_passe: String,
    pub serveur: String,
    pub profil: String,
    pub mac: String,
    pub temps_utilise: String,
    pub temps_limite: String,
    pub octets_limite: u64,
    pub octets_utilises: u64,
    pub commentaire: String,
    pub desactive: bool,
}

impl Utilisateur {
    fn depuis(l: &Ligne) -> Utilisateur {
        let nombre = |nom| l.champ(nom).parse::<u64>().unwrap_or(0);
        Utilisateur {
            id: l.champ(".id").into(),
            nom: l.champ("name").into(),
            mot_de_passe: l.champ("password").into(),
            serveur: l.champ("server").into(),
            profil: l.champ("profile").into(),
            mac: l.champ("mac-address").into(),
            temps_utilise: l.champ("uptime").into(),
            temps_limite: l.champ("limit-uptime").into(),
            octets_limite: nombre("limit-bytes-total"),
            octets_utilises: nombre("bytes-in") + nombre("bytes-out"),
            commentaire: l.champ("comment").into(),
            desactive: l.champ("disabled") == "true",
        }
    }

    /// Compte créé par le routeur lui-même, qui n'est pas un ticket.
    pub fn systeme(&self) -> bool {
        self.nom == "default-trial"
    }

    /// Mot de passe à montrer au client. Vide si le code suffit.
    pub fn mot_de_passe_distinct(&self) -> &str {
        if self.mot_de_passe == self.nom { "" } else { &self.mot_de_passe }
    }

    pub fn expiration(&self) -> Option<NaiveDateTime> {
        duree::expiration(&self.commentaire)
    }

    pub fn etat(&self) -> Etat {
        self.etat_a(Local::now().naive_local())
    }

    fn etat_a(&self, maintenant: NaiveDateTime) -> Etat {
        let utilise = duree::secondes(&self.temps_utilise).unwrap_or(0);
        let limite = duree::secondes(&self.temps_limite).unwrap_or(0);
        if self.desactive {
            Etat::Desactive
        } else if self.temps_limite == "1s"
            || self.expiration().is_some_and(|e| e <= maintenant)
            || (limite > 0 && utilise >= limite)
        {
            Etat::Expire
        } else if utilise == 0 && self.expiration().is_none() {
            Etat::Neuf
        } else {
            Etat::EnCours
        }
    }
}

pub async fn utilisateurs(c: &mut Client, profil: Option<&str>) -> Resultat<Vec<Utilisateur>> {
    let mut commande = Commande::new(&format!("{UTILISATEURS}/print")).champs(CHAMPS_LISTE);
    if let Some(profil) = profil {
        commande = commande.filtre("profile", profil);
    }
    let lignes = c.lignes(commande).await?;
    Ok(lignes.iter().map(Utilisateur::depuis).collect())
}

/// Un compte complet, mot de passe compris.
pub async fn utilisateur(c: &mut Client, id: &str) -> Resultat<Utilisateur> {
    let commande = Commande::new(&format!("{UTILISATEURS}/print")).filtre(".id", id);
    c.lignes(commande)
        .await?
        .first()
        .map(Utilisateur::depuis)
        .ok_or_else(|| Erreur::Refus("ce compte n'existe plus".into()))
}

/// Tickets d'un lot qui n'ont jamais servi, mots de passe compris, pour l'impression.
pub async fn tickets_du_lot(c: &mut Client, lot: &str) -> Resultat<Vec<Utilisateur>> {
    let commande = Commande::new(&format!("{UTILISATEURS}/print"))
        .filtre("comment", lot)
        .filtre("uptime", "0s");
    let lignes = c.lignes(commande).await?;
    Ok(lignes.iter().map(Utilisateur::depuis).collect())
}

pub async fn ajouter_utilisateur(c: &mut Client, u: &Utilisateur) -> Resultat<String> {
    let serveur = if u.serveur.is_empty() { "all" } else { &u.serveur };
    let temps = if u.temps_limite.is_empty() { "0" } else { &u.temps_limite };
    let mut commande = Commande::new(&format!("{UTILISATEURS}/add"))
        .attribut("server", serveur)
        .attribut("name", &u.nom)
        .attribut("password", &u.mot_de_passe)
        .attribut("profile", &u.profil)
        .attribut("limit-uptime", temps)
        .attribut("limit-bytes-total", &u.octets_limite.to_string())
        .attribut("comment", &u.commentaire);
    if !u.mac.is_empty() {
        commande = commande.attribut("mac-address", &u.mac);
    }
    Ok(c.executer(commande).await?.retour.unwrap_or_default())
}

/// Envoie seulement les champs qui ont changé.
pub async fn modifier_utilisateur(
    c: &mut Client,
    avant: &Utilisateur,
    apres: &Utilisateur,
) -> Resultat<()> {
    let limites = (avant.octets_limite.to_string(), apres.octets_limite.to_string());
    let temps = if apres.temps_limite.is_empty() { "0s" } else { &apres.temps_limite };
    let temps_avant = if avant.temps_limite.is_empty() { "0s" } else { &avant.temps_limite };
    let champs = [
        ("server", avant.serveur.as_str(), apres.serveur.as_str()),
        ("name", &avant.nom, &apres.nom),
        ("password", &avant.mot_de_passe, &apres.mot_de_passe),
        ("profile", &avant.profil, &apres.profil),
        ("mac-address", &avant.mac, &apres.mac),
        ("limit-uptime", temps_avant, temps),
        ("limit-bytes-total", &limites.0, &limites.1),
        ("comment", &avant.commentaire, &apres.commentaire),
    ];
    let mut commande = Commande::new(&format!("{UTILISATEURS}/set")).attribut(".id", &avant.id);
    let sans_changement = commande.mots().len();
    for (nom, ancien, nouveau) in champs {
        if ancien != nouveau {
            commande = commande.attribut(nom, nouveau);
        }
    }
    if commande.mots().len() > sans_changement {
        c.executer(commande).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Activer,
    Desactiver,
    RemettreAZero,
    Supprimer,
}

impl Action {
    pub fn depuis_cle(cle: &str) -> Option<Action> {
        Some(match cle {
            "activer" => Action::Activer,
            "desactiver" => Action::Desactiver,
            "zero" => Action::RemettreAZero,
            "supprimer" => Action::Supprimer,
            _ => return None,
        })
    }
}

pub async fn agir(c: &mut Client, action: Action, ids: &[String]) -> Resultat<()> {
    let verbe = match action {
        Action::Activer => "enable",
        Action::Desactiver => "disable",
        Action::RemettreAZero => "reset-counters",
        Action::Supprimer => "remove",
    };
    for id in ids {
        c.executer(Commande::new(&format!("{UTILISATEURS}/{verbe}")).attribut(".id", id))
            .await?;
    }
    Ok(())
}

// --- Lots de tickets ---

#[derive(Debug, Clone)]
pub struct Demande {
    pub quantite: usize,
    /// `true` : code unique. `false` : utilisateur et mot de passe différents.
    pub code_unique: bool,
    pub style: Style,
    pub longueur: usize,
    pub prefixe: String,
    pub serveur: String,
    pub profil: String,
    pub temps_limite: String,
    pub octets_limite: u64,
    pub commentaire: String,
}

#[derive(Debug)]
pub struct Lot {
    /// Commentaire commun à tous les tickets, qui identifie le lot.
    pub nom: String,
    pub crees: usize,
    /// Renseigné si la création s'est arrêtée avant la fin.
    pub erreur: Option<Erreur>,
}

/// Nom de lot au format de Mikhmon : "vc-391-12.28.26-commentaire".
fn nom_de_lot(code_unique: bool, commentaire: &str) -> String {
    let genre = if code_unique { "vc" } else { "up" };
    let numero: u32 = rand::random_range(100..1000);
    format!("{genre}-{numero}-{}-{commentaire}", Local::now().format("%m.%d.%y"))
}

/// Crée les tickets un par un. En cas de coupure, le lot contient ceux déjà créés.
pub async fn generer(c: &mut Client, d: &Demande) -> Resultat<Lot> {
    // Le numéro est tiré au hasard : on vérifie qu'un autre lot du jour ne l'a pas déjà.
    let mut nom = nom_de_lot(d.code_unique, &d.commentaire);
    while !c
        .lignes(Commande::new(&format!("{UTILISATEURS}/print")).filtre("comment", &nom).champs(".id"))
        .await?
        .is_empty()
    {
        nom = nom_de_lot(d.code_unique, &d.commentaire);
    }

    let mut lot = Lot { nom, crees: 0, erreur: None };
    let mut essais_de_suite = 0;
    while lot.crees < d.quantite {
        let code = format!("{}{}", d.prefixe, codes::generer(d.style, d.longueur));
        let mot_de_passe = if d.code_unique {
            code.clone()
        } else {
            codes::mot_de_passe(d.longueur)
        };
        let ticket = Utilisateur {
            nom: code,
            mot_de_passe,
            serveur: d.serveur.clone(),
            profil: d.profil.clone(),
            temps_limite: d.temps_limite.clone(),
            octets_limite: d.octets_limite,
            commentaire: lot.nom.clone(),
            ..Default::default()
        };
        match ajouter_utilisateur(c, &ticket).await {
            Ok(_) => {
                lot.crees += 1;
                essais_de_suite = 0;
            }
            // Code déjà pris : on en tire un autre, sans insister indéfiniment.
            Err(Erreur::Refus(m)) if m.contains("already have") => {
                essais_de_suite += 1;
                if essais_de_suite == 100 {
                    lot.erreur = Some(Erreur::Refus(
                        "presque tous les codes de cette longueur sont pris, augmentez la longueur".into(),
                    ));
                    break;
                }
            }
            Err(e) => {
                lot.erreur = Some(e);
                break;
            }
        }
    }
    // Rien n'a été créé : c'est un échec complet.
    match lot.erreur {
        Some(e) if lot.crees == 0 => Err(e),
        erreur => Ok(Lot { erreur, ..lot }),
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResumeLot {
    pub nom: String,
    pub profil: String,
    pub restants: usize,
}

/// Regroupe les tickets jamais utilisés par lot, les plus récents d'abord.
pub fn lots(utilisateurs: &[Utilisateur]) -> Vec<ResumeLot> {
    let mut lots: BTreeMap<&str, ResumeLot> = BTreeMap::new();
    for u in utilisateurs {
        let est_un_lot = u.commentaire.starts_with("vc-") || u.commentaire.starts_with("up-");
        // Même critère que l'impression : le compteur de temps est à zéro.
        if est_un_lot && duree::secondes(&u.temps_utilise).unwrap_or(0) == 0 {
            let lot = lots.entry(&u.commentaire).or_insert_with(|| ResumeLot {
                nom: u.commentaire.clone(),
                profil: u.profil.clone(),
                restants: 0,
            });
            lot.restants += 1;
        }
    }
    let mut lots: Vec<_> = lots.into_values().collect();
    lots.sort_by_key(|l| std::cmp::Reverse(date_du_lot(&l.nom)));
    lots
}

/// "vc-391-12.28.26-" → 2026-12-28
pub fn date_du_lot(nom: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(nom.split('-').nth(2)?, "%m.%d.%y").ok()
}

// --- Forfaits (profils) ---

#[derive(Debug, Clone, Default)]
pub struct Profil {
    pub id: String,
    pub nom: String,
    pub par_defaut: bool,
    pub pool: String,
    pub partages: String,
    pub debit: String,
    pub file_parente: String,
}

impl Profil {
    fn depuis(l: &Ligne) -> Profil {
        Profil {
            id: l.champ(".id").into(),
            nom: l.champ("name").into(),
            par_defaut: l.champ("default") == "true",
            pool: l.champ("address-pool").into(),
            partages: l.champ("shared-users").into(),
            debit: l.champ("rate-limit").into(),
            file_parente: l.champ("parent-queue").into(),
        }
    }
}

pub async fn profils(c: &mut Client) -> Resultat<Vec<Profil>> {
    let commande = Commande::new(&format!("{PROFILS}/print")).champs(CHAMPS_PROFIL);
    Ok(c.lignes(commande).await?.iter().map(Profil::depuis).collect())
}

/// Lit le script `on-login` d'un profil. Prend environ 30 s sur RouterOS 7.24.
pub async fn lire_script(c: &mut Client, profil_id: &str) -> Resultat<String> {
    let commande = Commande::new(&format!("{PROFILS}/print"))
        .filtre(".id", profil_id)
        .champs("on-login");
    let lignes = c.lignes(commande).await?;
    Ok(lignes.first().map_or("", |l| l.champ("on-login")).to_string())
}

/// Crée (`id` vide) ou modifie un profil. `script` à `None` laisse `on-login` intact.
pub async fn enregistrer_profil(
    c: &mut Client,
    p: &Profil,
    script: Option<&str>,
) -> Resultat<String> {
    let verbe = if p.id.is_empty() { "add" } else { "set" };
    let mut commande = Commande::new(&format!("{PROFILS}/{verbe}"));
    if !p.id.is_empty() {
        commande = commande.attribut(".id", &p.id);
    }
    let vide_ou = |v: &str| if v.is_empty() { "none".to_string() } else { v.to_string() };
    commande = commande
        .attribut("name", &p.nom)
        .attribut("address-pool", &vide_ou(&p.pool))
        .attribut("rate-limit", &p.debit)
        .attribut("shared-users", &p.partages)
        .attribut("parent-queue", &vide_ou(&p.file_parente));
    if p.id.is_empty() {
        commande = commande.attribut("status-autorefresh", "1m");
    }
    if let Some(script) = script {
        commande = commande.attribut("on-login", script);
    }
    let retour = c.executer(commande).await?.retour;
    Ok(retour.unwrap_or_else(|| p.id.clone()))
}

pub async fn supprimer_profil(c: &mut Client, id: &str) -> Resultat<()> {
    c.executer(Commande::new(&format!("{PROFILS}/remove")).attribut(".id", id)).await?;
    Ok(())
}

/// Noms des éléments d'un menu du routeur (serveurs, pools, files...).
pub async fn noms(c: &mut Client, chemin: &str) -> Resultat<Vec<String>> {
    let lignes = c.lignes(Commande::new(&format!("{chemin}/print")).champs("name")).await?;
    Ok(lignes.iter().map(|l| l.champ("name").to_string()).collect())
}

// --- Moniteur d'expiration ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moniteur {
    Actif,
    Desactive,
    Absent,
}

async fn chercher_moniteur(c: &mut Client) -> Resultat<Option<Ligne>> {
    let commande = Commande::new("/system/scheduler/print")
        .filtre("name", scripts::NOM_MONITEUR)
        .champs(".id,name,disabled");
    Ok(c.lignes(commande).await?.into_iter().next())
}

pub async fn moniteur(c: &mut Client) -> Resultat<Moniteur> {
    Ok(match chercher_moniteur(c).await? {
        None => Moniteur::Absent,
        Some(l) if l.champ("disabled") == "true" => Moniteur::Desactive,
        Some(_) => Moniteur::Actif,
    })
}

/// Installe le moniteur, ou le réactive. Ne touche à rien s'il est déjà actif.
pub async fn installer_moniteur(c: &mut Client) -> Resultat<()> {
    let source = scripts::moniteur();
    let commande = match chercher_moniteur(c).await? {
        None => Commande::new("/system/scheduler/add")
            .attribut("name", scripts::NOM_MONITEUR)
            .attribut("start-time", "00:00:00")
            .attribut("comment", "Mikhmon Expire Monitor"),
        Some(l) if l.champ("disabled") == "true" => {
            Commande::new("/system/scheduler/set").attribut(".id", l.champ(".id"))
        }
        Some(_) => return Ok(()),
    };
    let commande = commande
        .attribut("interval", "00:05:00")
        .attribut("on-event", &source)
        .attribut("disabled", "no");
    c.executer(commande).await?;
    Ok(())
}

// --- Clients connectés, état du routeur, journal ---

#[derive(Debug, Clone)]
pub struct Actif {
    pub id: String,
    pub utilisateur: String,
    pub adresse: String,
    pub mac: String,
    pub duree: String,
    pub reste: String,
    pub octets: u64,
}

pub async fn actifs(c: &mut Client) -> Resultat<Vec<Actif>> {
    let commande = Commande::new(&format!("{ACTIFS}/print"))
        .champs(".id,user,address,mac-address,uptime,session-time-left,bytes-in,bytes-out");
    let lignes = c.lignes(commande).await?;
    let nombre = |l: &Ligne, nom| l.champ(nom).parse::<u64>().unwrap_or(0);
    Ok(lignes
        .iter()
        .map(|l| Actif {
            id: l.champ(".id").into(),
            utilisateur: l.champ("user").into(),
            adresse: l.champ("address").into(),
            mac: l.champ("mac-address").into(),
            duree: l.champ("uptime").into(),
            reste: l.champ("session-time-left").into(),
            octets: nombre(l, "bytes-in") + nombre(l, "bytes-out"),
        })
        .collect())
}

pub async fn deconnecter(c: &mut Client, id: &str) -> Resultat<()> {
    c.executer(Commande::new(&format!("{ACTIFS}/remove")).attribut(".id", id)).await?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct EtatRouteur {
    pub identite: String,
    pub modele: String,
    pub version: String,
    pub processeur: String,
    pub allume_depuis: String,
    pub memoire_libre: u64,
    pub memoire_totale: u64,
    pub disque_libre: u64,
    pub disque_total: u64,
    pub comptes: u64,
    pub connectes: u64,
}

pub async fn etat(c: &mut Client) -> Resultat<EtatRouteur> {
    let identite = c.lignes(Commande::new("/system/identity/print")).await?;
    let r = c.lignes(Commande::new("/system/resource/print")).await?;
    let r = r.first().cloned().unwrap_or_default();
    // Le compte « default-trial » du routeur n'est pas un ticket.
    let comptes = compter(c, UTILISATEURS).await?.saturating_sub(1);
    Ok(EtatRouteur {
        identite: identite.first().map_or("", |l| l.champ("name")).into(),
        modele: r.champ("board-name").into(),
        version: r.champ("version").into(),
        processeur: r.champ("cpu-load").into(),
        allume_depuis: r.champ("uptime").into(),
        memoire_libre: r.champ("free-memory").parse().unwrap_or(0),
        memoire_totale: r.champ("total-memory").parse().unwrap_or(0),
        disque_libre: r.champ("free-hdd-space").parse().unwrap_or(0),
        disque_total: r.champ("total-hdd-space").parse().unwrap_or(0),
        comptes,
        connectes: compter(c, ACTIFS).await?,
    })
}

/// Nombre de clients connectés, pour savoir aussi si le routeur répond.
pub async fn nombre_connectes(c: &mut Client) -> Resultat<u64> {
    compter(c, ACTIFS).await
}

async fn compter(c: &mut Client, chemin: &str) -> Resultat<u64> {
    let commande = Commande::new(&format!("{chemin}/print")).attribut("count-only", "");
    let retour = c.executer(commande).await?.retour;
    Ok(retour.and_then(|n| n.parse().ok()).unwrap_or(0))
}

/// Dernières lignes du journal du hotspot : (heure, message), la plus récente d'abord.
pub async fn journal(c: &mut Client) -> Resultat<Vec<(String, String)>> {
    let commande = Commande::new("/log/print").champs("time,topics,message");
    let lignes = c.lignes(commande).await?;
    Ok(lignes
        .iter()
        .rev()
        .filter(|l| l.champ("topics").split(',').any(|t| t.trim() == "hotspot"))
        .map(|l| (l.champ("time").to_string(), l.champ("message").to_string()))
        .collect())
}

// --- Ventes ---

/// Une vente est rangée dans le nom d'un script :
/// "date-|-heure-|-utilisateur-|-prix-|-ip-|-mac-|-validité-|-profil-|-commentaire".
pub fn lire_vente(nom: &str) -> Option<Vente> {
    let c: Vec<&str> = nom.splitn(9, "-|-").collect();
    if c.len() < 8 {
        return None;
    }
    Some(Vente {
        date: duree::lire_date(c[0])?.to_string(),
        heure: c[1].into(),
        utilisateur: c[2].into(),
        prix: c[3].trim().parse().ok()?,
        ip: c[4].into(),
        mac: c[5].into(),
        validite: c[6].into(),
        profil: c[7].into(),
        commentaire: c.get(8).copied().unwrap_or("").into(),
    })
}

/// Ventes présentes sur le routeur, limitées aux mois donnés ("dec2026") ou toutes si vide.
pub async fn ventes(c: &mut Client, mois: &[String]) -> Resultat<Vec<Vente>> {
    let base = || Commande::new("/system/script/print").champs("name");
    let commandes = if mois.is_empty() {
        vec![base().filtre("comment", "mikhmon")]
    } else {
        mois.iter().map(|m| base().filtre("owner", m)).collect()
    };
    let mut ventes = Vec::new();
    for commande in commandes {
        let lignes = c.lignes(commande).await?;
        ventes.extend(lignes.iter().filter_map(|l| lire_vente(l.champ("name"))));
    }
    Ok(ventes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compte(commentaire: &str, utilise: &str, limite: &str) -> Utilisateur {
        Utilisateur {
            commentaire: commentaire.into(),
            temps_utilise: utilise.into(),
            temps_limite: limite.into(),
            ..Default::default()
        }
    }

    #[test]
    fn etats() {
        let midi = duree::expiration("2026-12-28 12:00:00").unwrap();
        let cas = [
            (compte("vc-391-12.28.26-", "0s", "1d"), Etat::Neuf),
            (compte("dec/29/2026 08:00:00 X", "1h", "1d"), Etat::EnCours),
            (compte("dec/28/2026 11:59:00 X", "1h", "1d"), Etat::Expire),
            (compte("dec/29/2026 08:00:00 X", "0s", "1s"), Etat::Expire),
            (compte("dec/29/2026 08:00:00 X", "1h", "1h"), Etat::Expire),
        ];
        for (compte, attendu) in cas {
            assert_eq!(compte.etat_a(midi), attendu, "{compte:?}");
        }
    }

    #[test]
    fn regroupe_les_lots() {
        let liste = [
            compte("vc-100-12.01.26-", "0s", ""),
            compte("vc-200-12.28.26-", "0s", ""),
            compte("vc-200-12.28.26-", "0s", ""),
            compte("vc-200-12.28.26-", "5m", ""),
            compte("dec/29/2026 08:00:00 X", "0s", ""),
        ];
        let lots = lots(&liste);
        assert_eq!(lots.len(), 2);
        assert_eq!((lots[0].nom.as_str(), lots[0].restants), ("vc-200-12.28.26-", 2));
    }

    #[test]
    fn vente_mikhmon() {
        let v = lire_vente("dec/25/2026-|-10:20:30-|-abc42-|-100-|-10.0.0.2-|-AA:BB-|-1d-|-24h-|-vc-1-")
            .unwrap();
        assert_eq!((v.date.as_str(), v.prix, v.profil.as_str()), ("2026-12-25", 100, "24h"));
        assert_eq!(v.commentaire, "vc-1-");
        assert_eq!(lire_vente("mon-script"), None);
    }
}
