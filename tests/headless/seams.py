"""seams.py REST FRAME...: the island's straight sides, caught mid-morph, must sit on whole pixels.

REST is the same crop with nothing there yet (the window behind). In each FRAME, every row
where the shape's left or right side runs straight is checked: the outermost covered pixel
has to be as solid as the one inside it. One that's only part covered is a seam: on a
see-through island with blur behind, the compositor frosts it whole, a hairline down the side.
Prints the count of such rows in each frame, then the total. Pure Python, like px.py.
"""
import sys, struct, zlib

def png(path):
    d = open(path, 'rb').read(); p = 8; idat = b''
    while p < len(d):
        l, t = struct.unpack('>I4s', d[p:p + 8]); c = d[p + 8:p + 8 + l]; p += 12 + l
        if t == b'IHDR': w, h, bd, ct = struct.unpack('>IIBB', c[:10])
        if t == b'IDAT': idat += c
    raw = zlib.decompress(idat); bpp = {2: 3, 6: 4}[ct]; st = w * bpp; rows = []; prev = bytes(st); i = 0
    for y in range(h):
        f = raw[i]; line = bytearray(raw[i + 1:i + 1 + st]); i += 1 + st
        for x in range(st):
            a = line[x - bpp] if x >= bpp else 0; b = prev[x]; c = prev[x - bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + b) & 255
            elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                q = a + b - c; pa, pb, pc = abs(q - a), abs(q - b), abs(q - c); pr = a if pa <= pb and pa <= pc else b if pb <= pc else c
                line[x] = (line[x] + pr) & 255
        rows.append([tuple(line[x * bpp:x * bpp + 3]) for x in range(w)]); prev = bytes(line)
    return rows

def diff(p, q):
    return sum(abs(a - b) for a, b in zip(p, q))

def soft_rows(rest, img):
    h, w = len(img), len(img[0])
    # Each row's outermost covered pixel from either side: None where the shape isn't.
    edges = []
    for y in range(h):
        cov = [x for x in range(w) if diff(img[y][x], rest[y][x]) > 12]
        edges.append((cov[0], cov[-1]) if cov else None)
    on = [y for y in range(h) if edges[y]]
    if not on:
        return 0
    # Clear of the corners and of anything drawn along the top.
    top, bottom = on[0] + 40, on[-1] - 40
    n = 0
    for side, inward in ((0, 1), (1, -1)):
        for y in range(max(top, 2), min(bottom, h - 2)):
            e = edges[y]
            if not e or any(edges[y + d] is None or edges[y + d][side] != e[side] for d in (-2, -1, 1, 2)):
                continue
            x = e[side]
            if not 0 <= x + inward < w:
                continue
            # Solid if it's the colour of the pixel inside it, not somewhere between that and the backdrop.
            if diff(img[y][x], img[y][x + inward]) > 9:
                n += 1
    return n

rest = png(sys.argv[1])
total = 0
for f in sys.argv[2:]:
    n = soft_rows(rest, png(f))
    total += n
    print(f.rsplit('/', 1)[-1], n)
print('total', total)
