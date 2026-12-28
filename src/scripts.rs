//! Scripts installés sur le routeur, identiques à ceux de la version PHP corrigée.

use crate::duree;

pub const NOM_MONITEUR: &str = "Mikhmon-Expire-Monitor";

/// Toutes les 5 minutes, bloque les comptes dont la date d'expiration est passée
/// (`limit-uptime=1s`). Aucun compte n'est supprimé.
const MONITEUR: &str = r#":local jour do={
:if ([:pick $d 4 5] = "-") do={ :return [:tonum ([:pick $d 0 4] . [:pick $d 5 7] . [:pick $d 8 10])] }
:local p [:find "janfebmaraprmayjunjulaugsepoctnovdec" [:pick $d 0 3]]
:if ([:typeof $p] != "num") do={ :return 99999999 }
:local m ($p / 3 + 1)
:if ($m < 10) do={ :set m ("0" . $m) }
:return [:tonum ([:pick $d 7 11] . $m . [:pick $d 4 6])]
}
:local auj [$jour d=[/system clock get date]]
:local heure [/system clock get time]
:if ([:typeof $auj] = "num" and $auj > 20240000 and $auj < 99999999) do={
:foreach i in=[/ip hotspot user find where limit-uptime!=1s and comment~"^(20[0-9][0-9]-[0-9][0-9]-[0-9][0-9] |[a-z][a-z][a-z]/[0-9][0-9]/20[0-9][0-9] )[0-9][0-9]:"] do={
:do {
:local c [/ip hotspot user get $i comment]
:local e [$jour d=$c]
:local h [:pick $c 12 20]
:if ([:pick $c 4 5] = "-") do={ :set h [:pick $c 11 19] }
:set h [:totime $h]
:if ([:typeof $e] = "num" and [:typeof $h] = "time") do={
:if ($e < $auj or ($e = $auj and $h <= $heure)) do={
:local n [/ip hotspot user get $i name]
/ip hotspot user set $i limit-uptime=1s
/ip hotspot active remove [find where user=$n]
}
}
} on-error={}
}
}"#;

/// Le script du moniteur, sur une seule ligne.
pub fn moniteur() -> String {
    MONITEUR.replace("{\n", "{ ").replace('\n', "; ")
}

/// Ce qui se passe à la fin de la validité, et si la vente est enregistrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Pas d'expiration.
    #[default]
    Aucun,
    Bloquer,
    BloquerEtVendre,
    Supprimer,
    SupprimerEtVendre,
}

impl Mode {
    /// Code utilisé par Mikhmon dans l'en-tête du script.
    pub fn code(self) -> &'static str {
        match self {
            Mode::Aucun => "0",
            Mode::Bloquer => "ntf",
            Mode::BloquerEtVendre => "ntfc",
            Mode::Supprimer => "rem",
            Mode::SupprimerEtVendre => "remc",
        }
    }

    pub fn depuis_code(code: &str) -> Mode {
        match code {
            "ntf" => Mode::Bloquer,
            "ntfc" => Mode::BloquerEtVendre,
            "rem" => Mode::Supprimer,
            "remc" => Mode::SupprimerEtVendre,
            _ => Mode::Aucun,
        }
    }

    fn enregistre_la_vente(self) -> bool {
        matches!(self, Mode::BloquerEtVendre | Mode::SupprimerEtVendre)
    }

    fn lettre(self) -> &'static str {
        match self {
            Mode::Supprimer | Mode::SupprimerEtVendre => "X",
            _ => "N",
        }
    }
}

/// Réglages d'un forfait, rangés par Mikhmon dans l'en-tête du script `on-login`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Forfait {
    pub mode: Mode,
    pub prix: u64,
    pub validite: String,
    pub prix_vente: u64,
    pub verrou_mac: bool,
    pub verrou_serveur: bool,
}

impl Forfait {
    /// Lit l'en-tête `:put (",mode,prix,validité,prix de vente,,verrou,verrou,")`.
    /// `None` si le script ne vient pas de Mikhmon.
    pub fn depuis_script(script: &str) -> Option<Forfait> {
        let entete = script.trim_start().strip_prefix(":put (\",")?;
        let entete = entete.split('"').next()?;
        let champs: Vec<&str> = entete.split(',').collect();
        let champ = |i: usize| champs.get(i).copied().unwrap_or("").trim();
        Some(Forfait {
            mode: Mode::depuis_code(champ(0)),
            prix: champ(1).parse().unwrap_or(0),
            validite: champ(2).to_string(),
            prix_vente: champ(3).parse().unwrap_or(0),
            verrou_mac: champ(5) == "Enable",
            verrou_serveur: !matches!(champ(6), "Disable" | ""),
        })
    }

    /// Prix à imprimer sur le ticket.
    pub fn prix_affiche(&self) -> i64 {
        let prix = if self.prix_vente > 0 { self.prix_vente } else { self.prix };
        i64::try_from(prix).unwrap_or(i64::MAX)
    }

    /// Construit le script `on-login`. Le nom du profil doit déjà avoir été vérifié.
    pub fn script(&self, profil: &str) -> Result<String, String> {
        let etat = |actif: bool| if actif { "Enable" } else { "Disable" };
        let (mac, serveur) = (etat(self.verrou_mac), etat(self.verrou_serveur));
        let mut suite = String::new();
        if self.mode.enregistre_la_vente() {
            suite += &format!(
                r#"; :local mac $"mac-address"; /system script add name="$date-|-$time-|-$user-|-{}-|-$address-|-$mac-|-{}-|-{profil}-|-$comment" owner="$month$year" source="$date" comment=mikhmon"#,
                self.prix, self.validite
            );
        }
        if self.verrou_mac {
            suite += r#"; [:local mac $"mac-address"; /ip hotspot user set mac-address=$mac [find where name=$user]]"#;
        }
        if self.verrou_serveur {
            suite += r#"; [:local mac $"mac-address"; :local srv [/ip hotspot host get [find where mac-address="$mac"] server]; /ip hotspot user set server=$srv [find where name=$user]]"#;
        }

        if self.mode == Mode::Aucun {
            return Ok(format!(
                r#":put (",,{},,{},noexp,{mac},{serveur},"){suite}"#,
                self.prix, self.prix_vente
            ));
        }

        let total = duree::secondes(&self.validite)
            .filter(|s| *s > 0)
            .ok_or("Validité invalide : écrivez par exemple 1d, 7d ou 5h")?;
        let jours = total / 86_400;
        let reste = total % 86_400;
        let reste = format!("{:02}:{:02}:{:02}", reste / 3600, reste / 60 % 60, reste % 60);
        let entete = format!(
            ",{},{},{},{},,{mac},{serveur},",
            self.mode.code(),
            self.prix,
            self.validite,
            self.prix_vente
        );
        // Les repères @...@ sont remplacés, le reste est envoyé tel quel au routeur.
        Ok(ON_LOGIN
            .replace('\n', " ")
            .replace("@entete@", &entete)
            .replace("@jours@", &jours.to_string())
            .replace("@reste@", &reste)
            .replace("@lettre@", self.mode.lettre())
            .replace("@suite@", &suite))
    }
}

/// À la première connexion, remplace le commentaire du compte par sa date d'expiration.
/// La date est calculée sans `/system scheduler`, qui bloquait le processeur du routeur.
const ON_LOGIN: &str = r#":put ("@entete@"); {:local comment [/ip hotspot user get [/ip hotspot user find where name="$user"] comment];
:local ucode [:pick $comment 0 2];
:if ($ucode = "vc" or $ucode = "up" or $comment = "") do={
:local versAncien do={ :if ([:pick $d 4 5] != "-") do={ :return $d };
:local p (([:tonum [:pick $d 5 7]] - 1) * 3);
:return ([:pick "janfebmaraprmayjunjulaugsepoctnovdec" $p ($p + 3)] . "/" . [:pick $d 8 10] . "/" . [:pick $d 0 4] . [:pick $d 10 [:len $d]]) };
:local date [$versAncien d=[/system clock get date]];
:local time [/system clock get time];
:local year [:pick $date 7 11]; :local month [:pick $date 0 3];
:local noms "janfebmaraprmayjunjulaugsepoctnovdec";
:local m ([:find $noms $month] / 3); :local y [:tonum $year];
:local j ([:tonum [:pick $date 4 6]] + @jours@);
:local h ($time + @reste@);
:if ($h >= 1d) do={ :set h ($h - 1d); :set j ($j + 1) };
:local fini false;
:while (!$fini) do={
:local l [:tonum [:pick "312831303130313130313031" ($m * 2) ($m * 2 + 2)]];
:if ($m = 1 and ($y % 4) = 0) do={ :set l 29 };
:if ($j > $l) do={ :set j ($j - $l); :set m ($m + 1); :if ($m = 12) do={ :set m 0; :set y ($y + 1) } }
else={ :set fini true } };
:if ($j < 10) do={ :set j ("0" . $j) };
:local exp ([:pick $noms ($m * 3) ($m * 3 + 3)] . "/" . $j . "/" . $y . " " . $h . " @lettre@");
/ip hotspot user set comment=$exp [find where name="$user"]@suite@ }}"#;

#[cfg(test)]
mod tests {
    use super::*;

    // Les fichiers de tests/donnees ont été produits par la version PHP.

    #[test]
    fn moniteur_identique_au_php() {
        assert_eq!(moniteur(), include_str!("../tests/donnees/moniteur.rsc"));
    }

    #[test]
    fn on_login_avec_verrous_identique_au_php() {
        let forfait = Forfait {
            mode: Mode::Supprimer,
            prix: 100,
            validite: "1d5h".into(),
            prix_vente: 150,
            verrou_mac: true,
            verrou_serveur: true,
        };
        let attendu = include_str!("../tests/donnees/onlogin-verrous.rsc");
        assert_eq!(forfait.script("test").unwrap(), attendu);
        assert_eq!(Forfait::depuis_script(attendu), Some(forfait));
    }

    /// Relit les vrais forfaits, les reconstruit et compare avec ce qui est sur le routeur.
    #[test]
    fn forfaits_reels_identiques() {
        let connus = crate::import::lire_onlogin(include_str!("../tests/donnees/onlogin.php"));
        assert_eq!(connus.len(), 5);
        for (_, id, script) in connus {
            let profil = script.split("-|-").nth(7).unwrap();
            let forfait = Forfait::depuis_script(&script).unwrap();
            assert_eq!(forfait.script(profil).unwrap(), script, "profil {id}");
        }
    }

    #[test]
    fn validite_obligatoire() {
        let forfait = Forfait { mode: Mode::Bloquer, ..Default::default() };
        assert!(forfait.script("x").is_err());
    }

    #[test]
    fn script_etranger() {
        assert_eq!(Forfait::depuis_script(":log info \"bonjour\""), None);
    }
}
