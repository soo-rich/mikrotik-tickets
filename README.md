# Tickets hotspot

Crée, imprime et suit les tickets d'un hotspot MikroTik. Remplace Mikhmon, sans PHP.

## Utiliser

Ouvre **Tickets hotspot** dans le menu des applications. L'application reste active après
la fermeture de la fenêtre ; pour l'arrêter : `pkill mikrotik-tickets`.

Après une modification du code, relance `./installer.sh` (puis `pkill mikrotik-tickets`
pour que la nouvelle version soit prise en compte).

```bash
mikrotik-tickets --aide                               # toutes les commandes
mikrotik-tickets importer <dossier mikhmon>           # routeurs et forfaits
mikrotik-tickets importer-ventes <fichier.csv> <nom>  # historique des ventes
mikrotik-tickets mot-de-passe                         # mot de passe oublié
```

## Données

Tout est dans `~/.local/share/mikrotik-tickets/donnees.db` : c'est le fichier à sauvegarder.
Il contient les mots de passe des routeurs en clair (l'application doit les envoyer au
routeur) ; il n'est lisible que par ton compte. Ne le partage pas.

## Fonctionnement

- Les tickets et les ventes gardent le format de Mikhmon : les deux programmes peuvent
  servir en même temps.
- À la première connexion d'un client, un script du routeur (`on-login`) écrit la date
  d'expiration dans le commentaire du compte et enregistre la vente.
- Toutes les 5 minutes, un autre script bloque les comptes expirés, sans les supprimer.
- RouterOS 7.24 met environ 30 s à renvoyer un script `on-login` : l'application en garde
  une copie. Après une modification dans Winbox, utilise « Relire sur le routeur ».

## Apprendre avec ce code

Ordre de lecture : `codes.rs` → `duree.rs` → `routeros.rs` → `hotspot.rs` → `base.rs` → `web/`.

Un faux routeur permet d'essayer sans risque :

```bash
cargo run --example faux_routeur                     # terminal 1
cargo run -- --base /tmp/essai.db --port 8091        # terminal 2
```

Puis ajoute un routeur à l'adresse `127.0.0.1:18728`, utilisateur `admin`, mot de passe `test`.

Idées d'exercices, du plus simple au plus difficile :

1. `codes.rs` : ajouter un style « majuscules et minuscules », avec son test.
2. `duree.rs` : afficher « 1 h 30 » à la place de « 1 heure 30 min ».
3. `tickets.css` et `imprimer.html` : créer un quatrième format de ticket.
4. `ventes.rs` : ajouter le total par année.
5. Ajouter une page qui liste les appareils (`/ip/hotspot/host`).

Avant de garder une modification : `cargo test` et `cargo clippy`.
