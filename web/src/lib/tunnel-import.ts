type Link = { k?:string; f?:string; n?:string; t?:string; tr?:string; p?:string; h?:string; ka?:string; po?:string; u?:boolean; uo?:boolean }
const words = "reverse direct iran kharej tcp tcpmux stealth pck ws wss wsmux wssmux kcp quic udp xdi sni spoof gre balance turbo aggressive throughput ip6gre stealth+ shadow scrap".split(" ")
const text=new TextDecoder("utf-8",{fatal:true})
function requireValid(value:unknown):asserts value {
  if(!value)throw new Error("Invalid BackPack Link")
}
function compact(bytes:Uint8Array):Link{
  const body=bytes.subarray(0,-3)
  let crc=-1
  for(const byte of body){
    crc^=byte
    for(let i=0;i<8;i++)crc=(crc>>>1)^((crc&1)?0xedb88320:0)
  }
  requireValid(body.length>0&&((~crc)&0xffffff)===bytes.slice(-3).reduce((a,b)=>a*256+b,0))
  let pos=0
  function take(n:number){
    requireValid(n>=0 && pos+n<=body.length)
    pos+=n
    return body.subarray(pos-n,pos)
  }
  const byte=()=>take(1)[0]!
  function number(){
    let result=0
    for(let i=0;i<10;i++){
      const b=byte()
      requireValid(i<9||b<2)
      result+=(b&127)*2**(7*i)
      if(b<128)return result
    }
    throw new Error("Invalid Number")
  }
  function string(){
    switch(byte()){
      case 0:return text.decode(take(number()))
      case 1:{const word=words[byte()];requireValid(word);return word}
      case 2:return take(4).join(".")
      case 3:return String(number())
      case 4:{
        const n=byte()
        requireValid(n>0)
        const max=62n**BigInt(n)
        const value=take(Math.ceil(max.toString(2).length/8)).reduce((acc,b)=>acc*256n+BigInt(b),0n)
        requireValid(value<max)
        let result="", v=value
        const dict="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
        for(let i=0;i<n;i++){result=dict[Number(v%62n)]+result;v/=62n}
        return result
      }
      default:throw new Error("Unknown Field")
    }
  }
  const link:Link={}
  const seen=new Set<number>()
  const keys:Record<number,string>={0:"k",1:"f",2:"n",3:"t",4:"tr",7:"p",8:"h",10:"po",66:"ka"}
  while(pos<body.length){
    const id=byte()
    requireValid(id<=66&&!seen.has(id))
    seen.add(id)
    if(id===11)link.u=true
    else if(id===54)link.uo=true
    else if([12,13,16,17,18,19,20,29,31,32,34,46,48,49,50,60].includes(id))number()
    else if(id===21)requireValid(byte()<=1)
    else if([26,27,28,53,56,61].includes(id))continue
    else if(id===30||id===33){
      const size=number()
      requireValid(size<=64)
      for(let i=0;i<size;i++)string()
    }else{
      const data=string()
      if(keys[id])Object.assign(link,{[keys[id]]:data})
    }
  }
  return link
}
async function decode(raw:string):Promise<Link>{
  requireValid(raw.length<=98304)
  const match=/^backpack:\/\/([12])\.([A-Za-z0-9_-]+)$/.exec(raw)
  requireValid(match)
  const bytes=Uint8Array.from(atob(match[2]!.replaceAll("-","+").replaceAll("_","/")),x=>x.charCodeAt(0))
  requireValid(bytes.length<=65536)
  if(match[1]==="2")return compact(bytes)
  const reader=new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip")).getReader()
  const dest=new Uint8Array(65536)
  let n=0
  try{
    while(true){
      const {done,value}=await reader.read()
      if(done)break
      requireValid(n+value.length<=dest.length)
      dest.set(value,n)
      n+=value.length
    }
  }finally{await reader.cancel()}
  return JSON.parse(text.decode(dest.subarray(0,n)))
}
function range(raw:string){
  requireValid(/^\d{1,5}(-\d{1,5})?$/.test(raw))
  const [a,b]=raw.split("-").map(Number)
  const start=a!, end=b??start
  requireValid(start>0&&end<=65535&&end>=start&&end-start<32)
  return Array.from({length:end-start+1},(_,i)=>start+i)
}
export async function drafts(raw:string,ingress:string,exit:string){
  requireValid(ingress&&exit&&ingress!==exit&&raw.length<=1048576)
  const lines=raw.trim().split(/\s+/)
  requireValid(lines.length>0&&lines.length<=32)
  const result=[]
  for(const line of lines){
    const l=await decode(line)
    const reverse=l.k==="reverse"
    requireValid((reverse||l.k==="direct")&&(!reverse||l.t)&&l.tr&&typeof l.po==="string"&&l.po.length<=2048)
    const ip=reverse?(l.f==="iran"?l.h:undefined):(l.f==="kharej"?l.h:l.ka)
    requireValid(typeof ip==="string"&&/^[a-fA-F0-9.:]+$/.test(ip)&&/^\d{1,5}$/.test(l.p??"")&&Number(l.p)>0&&Number(l.p)<65536)
    const maps=[]
    for(const spec of l.po.split(",")){
      const parts=spec.trim().split("=")
      requireValid(parts.length<=2)
      const src=range(parts[0]!.trim())
      const dst=parts.length===2?range(parts[1]!.trim().replace(/^127\.0\.0\.1:/,"")):src
      requireValid(dst.length===1||src.length===dst.length)
      for(const [i,listen] of src.entries()){
        const target=dst[i%dst.length]!
        if(!l.uo)maps.push({listen,target,udp:false})
        if(l.u||l.uo)maps.push({listen,target,udp:true})
        requireValid(maps.length<=32)
      }
    }
    requireValid(maps.length)
    const name=typeof l.n==="string"&&/^[a-zA-Z0-9.-]{1,48}$/.test(l.n)?l.n:"BP-"+l.p
    result.push({name,ingress,exit,enabled:false,reverse,transport:"auto",endpoints:[(ip.includes(":")?"["+ip+"]":ip)+":"+l.p],maps})
  }
  return result
}
