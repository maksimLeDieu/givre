#!/usr/bin/env python3
"""mot-de-passe-disque.py <root of the image>: the installer refuses a disk password under 8 characters.

Calamares (GPL-3.0-or-later, https://codeberg.org/Calamares/calamares) only has that limit for ZFS, and no setting for
the others: with btrfs, one letter was enough to "encrypt" a disk. The change, in src/modules/partition/gui/EncryptWidget.cpp:

     bool EncryptWidget::isZfsPassphraseTooShort( const QString& passphrase ) const
     {
    -    return m_filesystem == FileSystem::Zfs && passphrase.length() < ZFS_MIN_LENGTH;
    +    return passphrase.length() < ZFS_MIN_LENGTH;
     }

It is made in the built module, one byte: the jump "if ZFS" becomes a jump. The page then says so by itself (icon, message, "Suivant" off).
Another version of the module, where these instructions are not found exactly once, stops the build here.
"""
import pathlib
import sys

fichier = pathlib.Path(sys.argv[1]) / "usr/lib/calamares/modules/partition/libcalamares_viewmodule_partition.so"
debut = bytes.fromhex("f30f1efa 31c0 837f3416")                        # returns no, compares the file system with ZFS
suite = bytes.fromhex("04 c3 0f1f00 48837e1007 0f9ec0 c3")            # …otherwise: at most 7 characters
si_zfs, toujours = b"\x74", b"\xeb"
contenu = fichier.read_bytes()
if contenu.count(debut + toujours + suite) == 1:
    print("disk password: already 8 characters at least")
elif contenu.count(debut + si_zfs + suite) == 1:
    fichier.write_bytes(contenu.replace(debut + si_zfs + suite, debut + toujours + suite))
    print("disk password: 8 characters at least")
else:
    sys.exit(f"{fichier}: not the module this change was written for")
