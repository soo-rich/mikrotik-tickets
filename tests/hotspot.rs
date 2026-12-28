//! Teste les opérations du hotspot de bout en bout, avec un faux routeur.

#[path = "../examples/faux_routeur.rs"]
#[allow(dead_code)]
mod faux_routeur;

use mikrotik_tickets::{
    base::Routeur,
    codes::Style,
    hotspot::{self, Action, Demande, Moniteur, Profil, Utilisateur},
    routeros::{Client, Erreur},
};

async fn routeur() -> Routeur {
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hote = ecoute.local_addr().unwrap().to_string();
    tokio::spawn(faux_routeur::servir(ecoute, faux_routeur::menus()));
    Routeur { hote, utilisateur: "admin".into(), mot_de_passe: "test".into(), ..Default::default() }
}

async fn client() -> Client {
    hotspot::connecter(&routeur().await).await.unwrap()
}

fn demande(quantite: usize, longueur: usize, style: Style) -> Demande {
    Demande {
        quantite,
        code_unique: true,
        style,
        longueur,
        prefixe: String::new(),
        serveur: "all".into(),
        profil: "1h".into(),
        temps_limite: "1h".into(),
        octets_limite: 0,
        commentaire: "marché".into(),
    }
}

#[tokio::test]
async fn mauvais_mot_de_passe() {
    let r = Routeur { mot_de_passe: "faux".into(), ..routeur().await };
    assert!(matches!(hotspot::connecter(&r).await, Err(Erreur::Identifiants(_))));
}

#[tokio::test]
async fn routeur_eteint() {
    let r = Routeur { hote: "127.0.0.1:1".into(), ..Default::default() };
    assert!(matches!(hotspot::connecter(&r).await, Err(Erreur::Injoignable(_))));
}

#[tokio::test]
async fn cree_puis_supprime_un_lot() {
    let mut c = client().await;
    let lot = hotspot::generer(&mut c, &demande(25, 5, Style::MinusculesChiffres)).await.unwrap();
    assert_eq!(lot.crees, 25);
    assert!(lot.erreur.is_none());
    assert!(lot.nom.starts_with("vc-") && lot.nom.ends_with("-marché"));

    let tickets = hotspot::tickets_du_lot(&mut c, &lot.nom).await.unwrap();
    assert_eq!(tickets.len(), 25);
    assert!(tickets.iter().all(|t| t.nom == t.mot_de_passe && t.temps_limite == "1h"));

    let ids: Vec<_> = tickets.into_iter().map(|t| t.id).collect();
    hotspot::agir(&mut c, Action::Supprimer, &ids).await.unwrap();
    assert!(hotspot::tickets_du_lot(&mut c, &lot.nom).await.unwrap().is_empty());
}

/// Il n'existe que 512 codes de 3 chiffres : on doit s'arrêter proprement.
#[tokio::test]
async fn codes_epuises() {
    let mut c = client().await;
    let lot = hotspot::generer(&mut c, &demande(520, 3, Style::Chiffres)).await.unwrap();
    assert!(lot.crees > 400 && lot.crees <= 512, "{}", lot.crees);
    assert!(lot.erreur.is_some());
}

#[tokio::test]
async fn modifie_un_compte() {
    let mut c = client().await;
    let nouveau = Utilisateur { nom: "ali".into(), mot_de_passe: "a=b".into(), ..Default::default() };
    let id = hotspot::ajouter_utilisateur(&mut c, &nouveau).await.unwrap();
    let avant = hotspot::utilisateur(&mut c, &id).await.unwrap();
    assert_eq!(avant.mot_de_passe, "a=b");
    let apres = Utilisateur { temps_limite: "2h".into(), ..avant.clone() };
    hotspot::modifier_utilisateur(&mut c, &avant, &apres).await.unwrap();
    assert_eq!(hotspot::utilisateur(&mut c, &id).await.unwrap().temps_limite, "2h");
}

#[tokio::test]
async fn moniteur_installe_une_seule_fois() {
    let mut c = client().await;
    assert_eq!(hotspot::moniteur(&mut c).await.unwrap(), Moniteur::Absent);
    hotspot::installer_moniteur(&mut c).await.unwrap();
    hotspot::installer_moniteur(&mut c).await.unwrap();
    assert_eq!(hotspot::moniteur(&mut c).await.unwrap(), Moniteur::Actif);
}

#[tokio::test]
async fn script_du_profil_conserve() {
    let mut c = client().await;
    let p = hotspot::profils(&mut c).await.unwrap().into_iter().find(|p| p.nom == "special").unwrap();
    hotspot::enregistrer_profil(&mut c, &Profil { debit: "5M/5M".into(), ..p.clone() }, None).await.unwrap();
    assert!(hotspot::lire_script(&mut c, &p.id).await.unwrap().contains("maison"));
}

#[tokio::test]
async fn etat_ventes_et_journal() {
    let mut c = client().await;
    let etat = hotspot::etat(&mut c).await.unwrap();
    assert_eq!((etat.comptes, etat.connectes), (1, 1));
    assert_eq!(hotspot::ventes(&mut c, &[]).await.unwrap().len(), 2);
    assert_eq!(hotspot::ventes(&mut c, &["jan1999".into()]).await.unwrap().len(), 0);
    assert_eq!(hotspot::journal(&mut c).await.unwrap().len(), 1);
}
