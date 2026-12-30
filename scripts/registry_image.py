"""Build authored REGF boot hives from explicit release configuration.

No Windows hive or reference binary is used. Storage contains native REGF/HBIN,
allocated NK/VK/LI/SK cells and a shared self-relative System/Admin descriptor.
The kernel mounts these particular boot inputs read-only.
"""
from pathlib import Path
import json,struct

NIL=0xffffffff
def u16(buffer,at,value):struct.pack_into('<H',buffer,at,value)
def u32(buffer,at,value):struct.pack_into('<I',buffer,at,value)
def sid(*sub):return bytes([1,len(sub),0,0,0,0,0,5])+struct.pack('<'+'I'*len(sub),*sub)
def descriptor():
    system=sid(18);admin=sid(32,544);aces=[]
    for identity in [system,admin]:aces.append(struct.pack('<BBHI',0,0,8+len(identity),0xf003f)+identity)
    acl=struct.pack('<BBHHH',2,0,8+sum(map(len,aces)),len(aces),0)+b''.join(aces)
    return struct.pack('<BBHIIII',1,0,0x8004,20,20+len(system),0,20+len(system)+len(admin))+system+admin+acl

class Image:
    def __init__(self):self.cells=bytearray();self.keys=0
    def cell(self,payload):
        size=(len(payload)+11)&~7;index=32+len(self.cells)
        self.cells+=struct.pack('<i',-size)+payload+bytes(size-4-len(payload));return index
    def field(self,cell,at,value):u32(self.cells,cell-32+4+at,value)
    def build(self,name,paths):
        tree={'values':{},'children':{}}
        for path,values in paths.items():
            node=tree
            for part in path.split('\\'):
                if not part or '\0' in part:raise ValueError('Invalid registry key component')
                node=node['children'].setdefault(part,{'values':{},'children':{}})
            node['values']=values
        security=bytearray(20)+descriptor();security[:2]=b'sk';u32(security,16,len(security)-20)
        security_cell=self.cell(security);self.field(security_cell,4,security_cell);self.field(security_cell,8,security_cell)
        def key(name,node,parent,root=False):
            self.keys+=1;raw=name.encode('latin-1');nk=bytearray(76)+raw;nk[:2]=b'nk';u16(nk,2,0x20|(0xc if root else 0))
            u32(nk,16,parent)
            for at in [28,32,40,48]:u32(nk,at,NIL)
            u32(nk,44,security_cell);u16(nk,72,len(raw));cell=self.cell(nk)
            children=[key(name,child,cell) for name,child in sorted(node['children'].items(),key=lambda item:item[0].upper())]
            if children:
                index=self.cell(b'li'+struct.pack('<H',len(children))+struct.pack('<'+'I'*len(children),*children))
                self.field(cell,20,len(children));self.field(cell,28,index)
                self.field(cell,52,max(len(n.encode('utf-16le')) for n in node['children']))
            values=[];lengths=[]
            for name,value in sorted(node['values'].items(),key=lambda item:item[0].upper()):
                if '\0' in name:raise ValueError('Invalid value name')
                raw=name.encode('latin-1');kind={'sz':1,'expand_sz':2,'dword':4}[value['type']]
                data=struct.pack('<I',value['data']) if kind==4 else (value['data']+'\0').encode('utf-16le')
                vk=bytearray(20)+raw;vk[:2]=b'vk';u16(vk,2,len(raw));u32(vk,12,kind);u16(vk,16,1)
                if len(data)<=4:u32(vk,4,len(data)|0x80000000);vk[8:8+len(data)]=data
                else:
                    u32(vk,4,len(data))
                    if len(data)>0x3fd8:
                        segments=[self.cell(data[at:at+0x3fd8]) for at in range(0,len(data),0x3fd8)]
                        listing=self.cell(struct.pack('<'+'I'*len(segments),*segments))
                        stored=self.cell(b'db'+struct.pack('<HI',len(segments),listing))
                    else:stored=self.cell(data)
                    u32(vk,8,stored)
                values.append(self.cell(vk));lengths.append((len(raw)*2,len(data)))
            if values:
                self.field(cell,36,len(values));self.field(cell,40,self.cell(struct.pack('<'+'I'*len(values),*values)))
                self.field(cell,60,max(v[0] for v in lengths));self.field(cell,64,max(v[1] for v in lengths))
            return cell
        root=key(name,tree,NIL,True);self.field(security_cell,12,self.keys)
        size=(32+len(self.cells)+8+4095)&~4095;hbin=bytearray(size);hbin[:4]=b'hbin';u32(hbin,8,size)
        hbin[32:32+len(self.cells)]=self.cells;u32(hbin,32+len(self.cells),size-32-len(self.cells))
        header=bytearray(4096);header[:4]=b'regf'
        for at,value in [(4,1),(8,1),(20,1),(24,5),(32,1),(36,root),(40,size),(44,1)]:u32(header,at,value)
        checksum=0
        for word, in struct.iter_unpack('<I',header[:508]):checksum^=word
        u32(header,508,1 if checksum==0 else checksum-1 if checksum==NIL else checksum)
        return header+hbin

def build(root,tests=False,device_case=None,output=None,nt_build=None):
    configuration=json.loads((root/'boot/registry.json').read_text(encoding='utf-8'))
    if nt_build is not None:
        profile=configuration['SOFTWARE'][r'Microsoft\Windows NT\CurrentVersion']
        profile['CurrentBuildNumber']['data']=str(nt_build)
    output=Path(output) if output is not None else root/'target/registry'
    output.mkdir(parents=True,exist_ok=True)
    if device_case=='device-disabled':
        configuration['SYSTEM']['CurrentControlSet\\Services\\ata']['Start']['data']=4
    elif device_case=='device-mismatch':
        configuration['SYSTEM']['CurrentControlSet\\Services\\i8042']['HardwareID']['data']='DEADOS\\UNRELATED'
    if tests:
        classes=configuration['SOFTWARE']
        command={'':{'type':'expand_sz','data':'"%SystemRoot%\\System32\\process-probe.exe" --association "%1" %*'}}
        classes['Classes\\.ttf']={'':{'type':'sz','data':'DeadOS.TestAssoc'}}
        classes['Classes\\DeadOS.TestAssoc\\shell\\open\\command']=command
        classes['Classes\\Folder\\shell\\open\\command']=command
        classes['Classes\\deados-test']={'URL Protocol':{'type':'sz','data':''}}
        classes['Classes\\deados-test\\shell\\open\\command']=command
    for name,paths in configuration.items():(output/name).write_bytes(Image().build(name,paths))
    return list(configuration)

if __name__=='__main__':
    root=Path(__file__).resolve().parents[1]
    for name in build(root):print('Built authored hive:',name)
