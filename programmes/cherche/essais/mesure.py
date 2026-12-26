#!/usr/bin/env python3
"""mesure.py <givre-cherche> [number of files]: invents a home folder, talks to the program like pop-launcher does, prints times and memory."""
import json, os, random, shutil, subprocess, sys, tempfile, time
prog, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 200_000
m = tempfile.mkdtemp(prefix="cherche-mesure-"); random.seed(4)
mots = "photo vacances facture budget Noël été rapport projet musique contrat maison école devoir recette voiture jardin anniversaire copie image capture écran réunion lettre impôts assurance banque sauvegarde chanson vidéo film jeu notes liste plan travail stage cours maths histoire".split()
ext = "jpg png pdf odt docx mp3 mp4 txt xlsx zip rs py".split()
try:
    t = time.time(); dossiers = [m]; k = 0
    while k < n:
        d = os.path.join(random.choice(dossiers[-400:]) if random.random() < .7 else random.choice(dossiers), f"{random.choice(mots)} {len(dossiers)}")
        if d.count("/") > 11: continue
        os.mkdir(d); dossiers.append(d)
        for _ in range(random.randint(5, 35)):
            nom = f"{random.choice(mots)}{random.choice([' ', '-', '_', ' de '])}{random.choice(mots)} {random.randint(1, 99999)}.{random.choice(ext)}"
            os.close(os.open(os.path.join(d, nom), os.O_CREAT | os.O_WRONLY)); k += 1
            if k % 3: os.utime(os.path.join(d, nom), (time.time() - random.random() * 1e8,) * 2)
    print(f"{k} files in {len(dossiers)} folders, made in {time.time() - t:.0f} s", flush=True)
    p = subprocess.Popen([prog], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={**os.environ, "HOME": m, "XDG_DATA_HOME": m + "/.local/share"}, text=True, bufsize=1)
    def demande(q):
        t = time.perf_counter(); p.stdin.write(json.dumps({"Search": q}) + "\n"); r = []
        while True:
            l = json.loads(p.stdout.readline())
            if l == "Finished": return (time.perf_counter() - t) * 1000, r
            r.append(l["Append"])
    def memoire(c="VmRSS"): return int(next(l for l in open(f"/proc/{p.pid}/status") if l.startswith(c)).split()[1]) / 1024
    def cpu(): f = open(f"/proc/{p.pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
    t = time.time()
    while not any("›" in x["description"] or "Dossier" in x["description"] for x in demande("photo")[1]): time.sleep(.05)
    print(f"first list ready after {time.time() - t:.2f} s, {cpu():.2f} s of processor"); time.sleep(1)
    print(f"memory: {memoire():.1f} MB, highest {memoire('VmHWM'):.1f} MB")
    tous = []
    for q in ["vacances", "facture budget 2", "photo de vac", "écran", "sauvegarde jardin", "an", "e", "rapport projet maison", "zzzz", "notes liste plan travail"]:
        l = [demande(q[:i])[0] for i in range(1, len(q) + 1) for _ in range(3)]; tous += l; print(f"  {q!r}: mean {sum(l) / len(l):.1f} ms, worst {max(l):.1f} ms")
    tous.sort(); print(f"{len(tous)} letters: middle {tous[len(tous) // 2]:.1f} ms, 95 % under {tous[int(len(tous) * .95)]:.1f} ms, worst {tous[-1]:.1f} ms")
    c, t = cpu(), time.time(); time.sleep(8); print(f"at rest: {cpu() - c:.2f} s of processor in {time.time() - t:.0f} s")
    time.sleep(8); open(os.path.join(dossiers[50], "Un nouveau fichier.txt"), "w").close(); c = cpu(); demande(""); t = time.time()
    while not any(x["name"].replace("\u2060", "") == "Un nouveau fichier.txt" for x in demande("nouveau fichier")[1]): time.sleep(.01)
    print(f"a new file is found {(time.time() - t) * 1000:.0f} ms after the box opens"); time.sleep(1); print(f"memory after the second walk: {memoire():.1f} MB, highest {memoire('VmHWM'):.1f} MB, {cpu() - c:.2f} s of processor")
    p.stdin.close(); print("ends by itself:", p.wait(3) == 0)
finally: shutil.rmtree(m, ignore_errors=True)
