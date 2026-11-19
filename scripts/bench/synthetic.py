# Writes the synthetic page of docs/incremental.md 「数字」 (3605 elements: 600 li cards in a ul, 600 div.x.y.z) to stdout.
CSS = (
    "*,::after,::before{box-sizing:border-box;border:0 solid;margin:0;padding:0} ::selection{background:yellow} .x{color:red} "
    ".y .x{margin-top:2px} @media screen{.z{padding:1px}} .on .x{color:blue} .on{font-size:20px} .card + .card{margin-left:3px} "
    ".card:hover + .card{color:pink}"
)
card = '<li class="card z"><span class=x>t</span><p class="y"><span class=x>u</span></p></li>'
div = '<div class="x y z"><span class=x>t</span></div>'
print(f"<!doctype html><html><head><style>{CSS}</style></head><body><ul id=list>{card * 600}</ul>{div * 600}</body></html>", end="")
