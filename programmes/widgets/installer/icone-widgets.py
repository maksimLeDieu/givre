# Icon of the Widgets launcher, drawn with the recipe of icones-givre (source.tgz): put this next to dessins.py
import sys; from dessins import *
@ic
def widgets():
    s = tuile('glacier', .12); T = '#04103a'
    s.forme(rr(48, 46, 74, 74, 19), BLANC, bord=5, haut=6, force=.45, teinte=T)
    s.forme(tr('M85,83 L85,64 M85,83 L98,92', 7), GRAPH, bord=2.5, haut=2, force=.3); s.forme(ci(85, 83, 5), ('#ff8a5c', '#ea5426'), bord=3, mat='laque', haut=1.5, force=.3)
    s.forme(rr(134, 46, 74, 74, 19), ('#ffd277', '#f39a2a'), bord=5, haut=6, force=.45, teinte=T); s.forme(ci(171, 83, 17), ('#fffdf5', '#ffeec2'), bord=6, mat='laque', haut=2.5, force=.3, teinte='#5a2a00')
    s.forme(rr(48, 132, 160, 70, 19), BLANC, bord=5, haut=6, force=.45, teinte=T)
    s.forme(tr('M68,178 C86,178 88,154 106,154 S126,172 144,168 S168,150 188,150', 8), ('#6bb8ff', '#2f7bea', 0), bord=3, mat='laque', haut=2.5, force=.3); return s
if __name__ == '__main__': print(faire(('widgets', sys.argv[1])))
