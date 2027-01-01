# Centre Givre

L'état du PC et les logiciels, en un clic. Rust et libcosmic (version de COSMIC 1.12), rendu logiciel.
L'application ne change rien elle-même : elle lit et lance la commande `givre` (voir `../CONTRAT.md`).

    cargo build --release                                  # binaire : target/release/centre-givre
    cargo test
    GIVRE_COMMANDE=tests/givre target/release/centre-givre # essai avec une fausse commande

- `src/modele.rs` : données lues, tolérantes aux champs absents
- `src/commande.rs` : lecture du JSON et suivi des commandes longues
- `src/app.rs` : état et réactions ; `src/vues.rs` : pages ; `src/grille.rs` : grille de cartes

Installation : le binaire dans `/usr/bin`, `res/org.givre.Centre.desktop` dans `/usr/share/applications`,
`res/org.givre.Centre.svg` dans `/usr/share/icons/hicolor/scalable/apps`.
et `res/icones` dans `/usr/share/centre-givre/icones` (icônes des logiciels pas encore installés, tirées de Papirus, GPL-3.0).

## Les deux autres fenêtres

`src/bin/givre-code.rs` demande un code de 4 à 12 chiffres, ou montre une clé.
Le code sort sur la sortie standard. Retour : 0 validé, 1 annulé, 2 mauvaise utilisation, 3 « Code oublié ? ». `--cle -` lit la clé sur l'entrée standard. « Copier » a besoin de `wl-clipboard`.

`src/bin/assistant-givre/` est la discussion avec l'IA. Elle lance `/usr/share/givre/bin/givre-assistant` (ou `GIVRE_ASSISTANT`) et lui parle en JSON, une ligne par message : tous les types sont dans `dialogue.rs`. `tests/faux-assistant.py` est un faux moteur pour les essais.

    cargo build --release --bins
    GIVRE_ASSISTANT=tests/faux-assistant.py target/release/assistant-givre --question "exemple"

`assistant-givre --selection` (Windows + Maj + C) travaille sur le texte sélectionné dans un autre programme : tout est dans `selection.rs`.
Avant d'ouvrir la fenêtre, il demande au programme actif de copier sa sélection (`givre-assistant --copie`, qui rend ensuite le presse-papiers ; jamais Ctrl+C, qui arrête un programme dans un terminal), sinon il lit la sélection partagée (`wl-paste --primary`). 20 000 caractères au plus.
Le texte est montré, puis envoyé seulement avec un bouton, une touche de 1 à 6 ou une question. Le moteur le reçoit à part (`selection`, `tache`, `vers`), n'a alors aucun outil, et ensuite tout geste de cette discussion demande un vrai oui, même avec « Agir sans me demander ».
« Mettre à la place » copie la réponse, cache la fenêtre et lance `givre-colle`. Le bouton manque quand la réponse ou le texte est coupé, ou quand une autre sélection a pris la place.

    python3 ../dev/test-selection.py    # le moteur, sur un écran d'essai (dev/banc.sh)

## Trousseau

`src/bin/givre-trousseau/` est le gestionnaire de mots de passe. Il ne chiffre rien lui-même : `keepassxc-cli` écrit un fichier KeePass ordinaire, que KeePassXC ouvre aussi avec le code de secours.
Une petite serrure à part garde ce code derrière le mot de passe de la session (vérifié par PAM), et derrière une clé USB quand on en prépare une (`cle.rs`).
`modele.kdbx` et `modele-cle.kdbx` sont des coffres vides, sans secret : ils donnent leurs réglages aux vrais. `mots.txt` sert à fabriquer les phrases.
`src/bin/givre-trousseau-relais.rs` relie l'extension officielle KeePassXC-Browser à la fenêtre ouverte. Rien ne reste en mémoire quand le trousseau est fermé.
Les fichiers du système (service, règle udev, PAM, politique de Firefox) sont dans `trousseau.tgz`, avec les sources du paquet.
