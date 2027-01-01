# Givre

Un système d'exploitation pour PC, rapide et soigné, fait pour jouer, travailler et programmer. Il est basé sur [Arch Linux](https://archlinux.org), [CachyOS](https://cachyos.org) et le bureau [COSMIC](https://github.com/pop-os/cosmic-epoch).

![Quatre photos de Givre : Quatuor, Ondes, les thèmes et le panneau rapide](images/givre.jpg)

C'est un projet personnel, encore en essai, sans aucune garantie. L'image d'installation n'est pas publiée ici.

## Les mises à jour

La branche [`canal`](../../tree/canal) contient la dernière version. Les PC qui ont Givre la lisent tout seuls :

1. Givre cherche une nouvelle version après chaque démarrage, puis toutes les 6 heures.
2. Il vérifie la signature de chaque fichier. Un fichier modifié est refusé.
3. Il propose « Mettre à jour et redémarrer » ou « Mettre à jour et arrêter ».
4. Il crée un point de retour juste avant, pour pouvoir revenir en arrière.

Il n'y a rien à télécharger à la main.

Clé de signature : `AE85 31AE 9EE6 D7F1 E194 C820 1968 1EDC 8041 2F60`

## Les licences et les sources

Givre est un logiciel libre, sous licence [GPL 3 ou suivante](LICENSE). Il contient aussi des programmes de COSMIC modifiés et des dessins d'autres projets : la liste est dans [LICENCES.md](LICENCES.md).

- [`sources`](sources) : les changements faits aux programmes de COSMIC, et les applications Ondes, Quatuor, Téléphone et Thèmes. [LISEZMOI-sources.txt](sources/LISEZMOI-sources.txt) dit où prendre les programmes d'origine et comment tout refaire.
- [`programmes`](programmes) : Centre Givre, l'assistant, « Filmer l'écran », « Protéger mes fichiers », « Trousseau » (les mots de passe) et les petites fenêtres (`centre`), les widgets (`widgets`), la recherche (`cherche`), « afficher le bureau » et le collage (`fenetres`).

Les commandes et les réglages de Givre sont des textes : ils se lisent directement dans les fichiers de la branche `canal`.

Les noms et les logos des autres programmes appartiennent à leurs propriétaires. Givre n'est ni fait, ni approuvé par eux.
