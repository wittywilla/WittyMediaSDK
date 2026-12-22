"""Makes the guide typefaces: Latin, Greek and Cyrillic of the Noto fonts, under families of their own."""
import sys
from fontTools.ttLib import TTFont
from fontTools import subset
N="/usr/share/fonts/google-noto/"; V="/usr/share/fonts/google-noto-vf/"
out=sys.argv[1]
KEEP=[*range(0x20,0x530),*range(0x1E00,0x2000),*range(0x2000,0x2070),*range(0x20A0,0x20C1),*range(0x2100,0x2150),*range(0x2190,0x2194),0x2212,0x221E,0x2026,0x25CF]
for src,name,family,style in [(N+"NotoSans-Condensed.ttf","Narrow","Witty Narrow","Regular"),(N+"NotoSans-CondensedBold.ttf","Narrow-Bold","Witty Narrow","Bold"),(V+"NotoSansMono[wght].ttf","Mono","Witty Mono","Regular"),(V+"NotoSerif[wght].ttf","Serif","Witty Serif","Regular")]:
    o=subset.Options(); o.hinting=False; o.layout_features=["kern","liga","mark","mkmk","ccmp","locl","tnum","lnum"]; o.name_IDs=[0,1,2,3,4,5,6,13,14]; o.notdef_outline=True
    f=TTFont(src); s=subset.Subsetter(o); s.populate(unicodes=KEEP); s.subset(f)
    n=f["name"]
    for i in (16,17,21,22): n.removeNames(nameID=i)
    for i,v in ((1,family),(2,style),(3,f"{family} {style}; from Noto"),(4,f"{family} {style}"),(6,f"{family.replace(chr(32),chr(45))}-{style}")): 
        n.removeNames(nameID=i); n.setName(v,i,3,1,0x409)
    f["OS/2"].usWidthClass=5
    f.save(f"{out}/{name}.ttf"); f.flavor="woff2"; f.save(f"{out}/{name}.woff2")
    print(name,[ (a.axisTag,a.minValue,a.maxValue) for a in f["fvar"].axes] if "fvar" in f else "", f["OS/2"].usWeightClass, n.getDebugName(0), "|", n.getDebugName(13))
