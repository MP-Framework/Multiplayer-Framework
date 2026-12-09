"""Remove builder-home prefixes from native diagnostic strings without moving data.
Rust path remapping does not cover C++ __FILE__ strings. Only non-executable
.rdata is eligible; code sections must remain byte-for-byte identical.
Usage: python tools/scrub_build_paths.py <release.dll> [builder-home]
"""
import hashlib
import os
from pathlib import Path
import struct
import sys

path=Path(sys.argv[1]); prefix=sys.argv[2] if len(sys.argv)>2 else os.environ['USERPROFILE']
data=bytearray(path.read_bytes()); original=bytes(data)
assert data[:2]==b'MZ'
pe=struct.unpack_from('<I',data,0x3C)[0];assert data[pe:pe+4]==b'PE\0\0'
n=struct.unpack_from('<H',data,pe+6)[0]; opt=struct.unpack_from('<H',data,pe+20)[0]
sections=[]
for i in range(n):
 at=pe+24+opt+i*40;name=bytes(data[at:at+8]).rstrip(b'\0')
 size,offset=struct.unpack_from('<II',data,at+16);flags=struct.unpack_from('<I',data,at+36)[0]
 sections.append((name,offset,offset+size,flags))
variants={prefix,prefix.replace('\\','/'),prefix.replace('\\','\\\\')}
needles=[]
for value in variants:
 for encoding in ('utf-8','utf-16-le'):
  needle=value.encode(encoding)
  replacement='~'.encode(encoding)
  padding='_'.encode(encoding)
  assert (len(needle)-len(replacement))%len(padding)==0
  needles.append((needle,replacement+padding*((len(needle)-len(replacement))//len(padding))))
count=0
for needle,replacement in sorted(needles,key=lambda pair:-len(pair[0])):
 pos=0
 while (pos:=data.lower().find(needle.lower(),pos))>=0:
  section=next((s for s in sections if s[1]<=pos and pos+len(needle)<=s[2]),None)
  assert section is not None and section[0]==b'.rdata' and not section[3]&0x20000000, 'Builder path outside diagnostic data; refusing to modify'
  data[pos:pos+len(needle)]=replacement;pos+=len(needle);count+=1
assert len(data)==len(original)
for name,start,end,flags in sections:
 if flags&0x20000000:
  assert data[start:end]==original[start:end], 'Executable bytes changed'
for needle,_ in needles: assert needle.lower() not in data.lower()
path.write_bytes(data)
print('Scrubbed',count,'diagnostic source-path prefixes; executable sections unchanged; SHA256',hashlib.sha256(data).hexdigest())
