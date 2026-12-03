"""Generate generic deterministic development icons; no external assets."""
import struct, zlib
from pathlib import Path
out = Path(__file__).resolve().parent / "src-tauri" / "icons"
out.mkdir(parents=True, exist_ok=True)
def chunk(name, data):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name+data)&0xffffffff)
n=64
rows=[]
for y in range(n):
    row=bytearray([0])
    for x in range(n):
        dist=abs(x-31.5)+abs(y-31.5)
        row.extend((65,213,165,255) if 17<dist<25 else (9,13,17,255))
    rows.append(row)
png=b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",n,n,8,6,0,0,0))+chunk(b"IDAT",zlib.compress(b"".join(rows)))+chunk(b"IEND",b"")
(out/"icon.png").write_bytes(png)
(out/"icon.ico").write_bytes(struct.pack("<HHH",0,1,1)+struct.pack("<BBBBHHII",n,n,0,0,1,32,len(png),22)+png)
