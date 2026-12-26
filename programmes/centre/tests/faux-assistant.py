#!/usr/bin/env python3
# Faux moteur pour les essais. MODE: claude (à connecter) | un | mort | rien | coupe (réponse à un texte qui s'arrête avant la fin)
import json,os,sys,time,threading,queue
M=os.environ.get("MODE","")
# Reading the selection is the real program's work: the stand-in only plays the answers.
if "--copie" in sys.argv:
    vrai="/usr/share/givre/bin/givre-assistant"
    if os.path.exists(vrai): os.execv(vrai,[vrai,"--copie"])
    sys.exit(1)
def d(**k): print(json.dumps(k,ensure_ascii=False),flush=True)
def pret(e="a_connecter"): d(type="pret",moteur="local",moteurs=[{"id":"claude","nom":"Claude","etat":e,"message":"Connecte ton compte Claude pour des réponses plus poussées. Une page web va s'ouvrir."},{"id":"local","nom":"Sur ce PC","etat":"a_installer" if M=="installer" else "pret","message":"L'IA locale n'est pas encore installée. Elle prend 5 Go."}])
if M=="mort": time.sleep(1); sys.exit(1)
if M=="lent": time.sleep(2)
pret()
q=queue.Queue()
def lit():
    for l in sys.stdin: print("RECU",l.strip(),file=sys.stderr,flush=True); q.put(json.loads(l))
    print("EOF",file=sys.stderr,flush=True); os._exit(0)
threading.Thread(target=lit,daemon=True).start()
T="""## Trois façons de faire

Voici **ce que je te propose**, avec du `code en ligne` et un [lien](https://www.python.org).

1. Ouvre le dossier *Images*
2. Lance le script
   - avec Python 3
   - ou en double-cliquant

```python
from pathlib import Path

for photo in Path("~/Images").expanduser().glob("*.jpg"):
    print(photo.name, photo.stat().st_mtime)  # une ligne volontairement très longue pour voir comment elle défile dans le bloc
```

| Jeu | Taille |
|---|---|
| Minecraft | 1 Go |
| Fortnite | 60 Go |

> Pense à faire une copie avant.

Et un [mauvais lien](file:///etc/passwd).
"""
# Un texte sélectionné : ce que répondrait l'IA à chaque bouton (« dit » arrive petit à petit, « resultat » est le texte à remettre)
D={"expliquer":"**En une phrase :** la personne a reçu un courrier et ne comprend pas la somme demandée.\n\n- *la somme demandée* : le montant à payer\n- *trois lignes* : le détail de la facture",
 "resumer":"**L'essentiel :** Paul demande une explication sur une facture.\n\n- il a reçu le courrier hier\n- il ne comprend pas trois lignes",
 "erreur":"**La cause :** `prix` est un texte, pas un nombre.\n\n```python\ntotal = float(prix) * 2\n```"}
R={"corriger":("Bonjour madame,\n\nJe vous écris car j'ai reçu votre courrier hier et je ne comprends pas la somme demandée. Pouvez-vous m'expliquer ces trois lignes ?\n\nMerci d'avance,\nPaul","7 corrections : ecris → écris, recu → reçu, courier → courrier, comprend → comprends, demander → demandée…"),
 "traduire":("Dear Madam,\n\nI am writing because I received your letter yesterday and I do not understand the amount requested. Could you explain these three lines to me?\n\nThank you in advance,\nPaul",""),
 "repondre":("Bonjour Paul,\n\nMerci pour votre message. Ces trois lignes correspondent à […]. Je reste à votre disposition si vous avez d'autres questions.\n\nBien à vous,","")}
def texte(m):
    s,k=m["selection"],m.get("tache",""); d(type="etape",texte="Je lis ton texte"); time.sleep(.4)
    x=R[k][0] if k in R else D.get(k) or f"Tu demandes « {m['texte']} » sur un texte de {len(s)} caractères, qui commence par « {s[:40]} »."
    for i in range(0,len(x),6):
        if stop(): d(type="fin"); return
        d(type="texte",ajout=x[i:i+6]); time.sleep(.01)
    if k in R: d(type="resultat",texte=x,note=R[k][1],entier=M!="coupe")
    d(type="fin")
def stop():
    try:
        m=q.get_nowait()
        if m["type"]=="stop": return True
        q.put(m)
    except queue.Empty: pass
while True:
    m=q.get()
    if m["type"]=="prepare":
        d(type="etape",texte="J'attends ta connexion dans le navigateur"); time.sleep(1); pret("pret"); d(type="fin")
    if m["type"]!="question": continue
    if m.get("selection"): texte(m); continue
    t=m["texte"]
    if "bloque" in t:
        d(type="etape",texte="Je suis bloqué"); time.sleep(999)
    if "fichier" in t or "PDF" in t:
        d(type="etape",texte="Je cherche dans tes fichiers"); time.sleep(.5)
        d(type="texte",ajout="J'ai trouvé deux fichiers :")
        d(type="fichiers",liste=[{"nom":"Facture internet décembre.pdf","chemin":"/tmp/x/Facture.pdf","dossier":"Téléchargements","date":"hier à 18:02"},{"nom":"Factures","chemin":"/tmp","dossier":"Documents","date":""},{"nom":"Un nom de fichier vraiment beaucoup trop long pour tenir sur une seule ligne de la fenêtre.pdf","chemin":"/tmp/b.pdf","dossier":"Documents","date":"12 décembre"}])
        d(type="liens",liste=[{"titre":"Lire un PDF sous Linux","adresse":"https://wiki.archlinux.org/title/PDF"},{"titre":"Piège","adresse":"javascript:alert(1)"}])
        d(type="demande",id=1,texte="Je peux déplacer ces 2 fichiers dans Documents/Factures. Je le fais ?",oui="Déplacer",non="Laisser")
        r=q.get(); d(type="texte",ajout="C'est fait." if r.get("oui") else "Je n'ai rien touché."); d(type="fin"); continue
    if "erreur" in t: d(type="erreur",texte="Pas de connexion à Internet."); d(type="fin"); continue
    d(type="etape",texte="Je réfléchis"); time.sleep(.3)
    n=40 if "long" in t else 1
    for i in range(0,len(T)*n,12):
        if stop(): break
        d(type="texte",ajout=(T*n)[i:i+12]); time.sleep(.004 if n==1 else .01)
    d(type="fin")
