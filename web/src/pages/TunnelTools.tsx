import { useState } from "react"
import { useQuery } from "@tanstack/react-query"
import { toast } from "sonner"
import { apiFetch } from "@/lib/api"
import { useI18n } from "@/lib/i18n"
import { Button, Badge, InlineAlert, Input } from "@/components/ui/primitives"
import { CopyableField } from "@/components/ui/origin-inputs"
import { AppSelect } from "@/components/ui/select"
import { ConfirmAction } from "@/components/confirm-action"
import { drafts } from "@/lib/tunnel-import"

type Profile={mode:string;pool:number}
type Limits={every:number;max_ms:number;max_rss:number;min_kbps:number;max_cpu:number}
type Sample={at:number;transport:string;pool:number;kbps:number;rtt_us:number;cpu?:number;rss?:number;survey:boolean}
type Slot={online:boolean;current:string;latest:string;previous?:string;target?:string;result:string}
export type Releases=Record<string,Slot>
export type Insight={limits:Limits;history:Sample[];count:number;alerts:string[];trial?:{cursor:number;profiles:Profile[];speeds:number[]};outcome:string;winner?:Profile}
type Host={id:string;name:string}
type Refresh={refresh:()=>Promise<unknown>}
function useBi(){
 const {locale}=useI18n()
 return (fa:string,en:string)=>locale==="fa"?fa:en
}
async function post(path:string,body:unknown){
 return apiFetch(path,{method:"POST",body:JSON.stringify(body)})
}
export function Flags({data}:{data?:Insight}){
 const bi=useBi()
 const labels:Record<string,string>={offline:bi("قطع مسیر","Offline"),memory:bi("حافظهٔ بالا","High Memory"),cpu:bi("بار پردازنده","High CPU"),latency:bi("تأخیر بالا","High Latency"),speed:bi("افت سرعت","Low Throughput")}
 if(data?.trial)return <Badge tone="blue">{bi("آزمون روش‌ها","Testing Paths")} {data.trial.cursor+1}/{data.trial.profiles.length}</Badge>
 if(!data?.alerts.length)return null
 return <div className="flex flex-wrap gap-1">{data.alerts.map(x=><Badge key={x} tone="orange">{labels[x]}</Badge>)}</div>
}
export function Quality({id,revision,data,eligible,refresh}:{id:string;revision:string;data:Insight;eligible:boolean}&Refresh){
 const bi=useBi()
 const [form,setForm]=useState(data.limits)
 const [busy,setBusy]=useState(false)
 const [expand,setExpand]=useState(false)
 const url="/managed-tunnels/"+id+"/quality"
 const history=useQuery({queryKey:["tunnel-history",id,revision,data.count,data.history.at(-1)?.at],queryFn:()=>apiFetch<Sample[]>(url),enabled:expand})
 const action=async (action:string)=>{
   setBusy(true)
   try{await post(url,{action,revision,limits:action==="limits"?form:undefined});await refresh();toast.success(bi("درخواست ثبت شد","Request Saved"))}
   catch(e){toast.error(String(e))}
   finally{setBusy(false)}
 }
 const trial=data.trial
 const items=expand&&history.data?history.data:data.history
 const cols:[keyof Limits,string,number][]=[["max_ms",bi("تأخیر، میلی‌ثانیه","RTT In ms"),60000],["min_kbps",bi("حداقل سرعت، Kbps","Minimum Kbps"),1000000000],["max_cpu",bi("پردازندهٔ عامل، ٪","Agent CPU %"),10000],["max_rss",bi("حافظهٔ عامل، MiB","Agent RSS In MiB"),1000000]]
 return <section className="space-y-4 border-t border-[#6E6E6E]/30 pt-4">
  <div className="flex flex-wrap items-center justify-between gap-2"><strong>{bi("انتخاب خودکار روش و تعداد اتصال","Choose Transport And Pool")}</strong><Flags data={data}/></div>
  <p className="text-xs leading-6 text-[#FDFDFD]/70">{bi("روی یک پورت آزمایشی بدون کاربر اجرا کنید. در هر مرحله سه نمونه گرفته می‌شود. در پایان، سریع‌ترین روش پایدار ذخیره می‌شود. گروه‌ها و QUIC ثابت باید جداگانه تست شوند.","Use An Idle Test Port. Three Samples Per Profile. The Best Stable Profile Is Saved. Fixed QUIC And Groups Require Separate Tests.")}</p>
  {trial?<div className="flex flex-wrap items-center gap-3"><bdi className="font-mono" dir="ltr">{trial.profiles[trial.cursor]?.mode.toUpperCase()} · {trial.speeds.length}/3</bdi><Button size="sm" disabled={busy} onClick={()=>void action("cancel")}>{bi("لغو و بازگشت","Cancel And Restore")}</Button></div>:
    <ConfirmAction label={bi("آزمون و انتخاب خودکار","Test And Select")} disabled={!eligible||busy} description={bi("تا ۸ دقیقه روش انتقال عوض می‌شود و ممکن است ارتباط قطع شود. حدود ۵۴ مِبی‌بایت دادهٔ آزمایشی مصرف می‌شود. ادامه می‌دهید؟","May Interrupt Connections For Up To 8 Minutes. Uses Up To 54 MiB Of Test Payload. Continue?")} run={()=>action("survey")}/>}
  {!eligible&&!trial&&<p className="text-xs">{bi("هر دو عامل ۰٫۷ باید متصل و بدون نشست فعال باشند. از روش خودکار یا روش مبتنی بر TCP استفاده کنید.","Requires Two Idle 0.7 Agents And Auto Or A TCP-Based Mode.")}</p>}
  {data.winner&&<p>{bi("انتخاب نهایی","Selected")} <bdi dir="ltr" className="font-mono">{data.winner.mode.toUpperCase()} · {data.winner.pool||bi("تکی","Single")}</bdi></p>}
  {["expired","failed","cancelled"].includes(data.outcome)&&<p className="text-[#F08700]">{bi("تنظیمات اصلی حفظ شد","Original Profile Kept")}</p>}
  <strong className="block">{bi("پایش دوره‌ای و هشدارها","Scheduled Tests And Alerts")}</strong>
  <p className="text-xs leading-6 text-[#FDFDFD]/70">{bi("سنجش ۲۵۶ کیبی‌بایتی فقط در زمان بیکاری انجام می‌شود. صفر هر هشدار را غیرفعال می‌کند. مصرف عامل مربوط به کل نود است.","256 KiB Tests Run When Idle. Zero Disables A Threshold. CPU And RSS Cover The Node Agent.")}</p>
  <AppSelect value={String(form.every)} options={[0,1,5,15,60].map(n=>({value:String(n),label:n?bi("هر "+n+" دقیقه","Every "+n+" Minutes"):bi("فقط دستی","Manual Only")}))} onValueChange={v=>setForm({...form,every:Number(v)})}/>
  <div className="grid grid-cols-2 gap-3">{cols.map(([k,label,max])=><label key={k} className="min-w-0 space-y-2 text-xs"><span>{label}</span><Input type="number" dir="ltr" min={0} max={max} value={form[k]} onChange={e=>setForm({...form,[k]:Number(e.target.value)})}/></label>)}</div>
  <Button disabled={busy||cols.some(([k,,max])=>!Number.isInteger(form[k])||form[k]<0||form[k]>max)} onClick={()=>void action("limits")} size="sm">{bi("ذخیرهٔ هشدارها","Save Alerts")}</Button>
  <div className="flex items-center justify-between gap-2"><strong>{bi("تاریخچهٔ سرعت","Speed History")} ({data.count}/96)</strong>{!!items.length&&<ConfirmAction label={bi("پاک کردن","Clear")} disabled={busy||!!trial} description={bi("نمونه‌های ذخیره‌شده حذف می‌شوند.","Delete Stored Measurements?")} run={()=>action("clear")}/>}</div>
  <div className="max-h-72 overflow-auto">{items.slice().reverse().map(r=><div key={r.at+"-"+r.transport} className="flex flex-wrap items-center justify-between gap-2 border-b border-[#6E6E6E]/30 py-2 text-xs">
    <time>{new Date(r.at*1000).toLocaleString(bi("fa-IR","en-GB"))}</time><bdi dir="ltr">{r.transport.toUpperCase()} · {r.pool||1}</bdi><bdi dir="ltr" className="font-mono">{(r.kbps/1000).toFixed(2)} Mbps</bdi>
  </div>)}</div>
  {!items.length&&<p className="text-xs">{bi("هنوز نمونه‌ای ذخیره نشده است.","No Samples Yet.")}</p>}
  {data.count>8&&<Button size="sm" variant="ghost" onClick={()=>setExpand(!expand)}>{expand?bi("آخرین ۸ نمونه","Last 8"):bi("نمایش همه","Show All")}</Button>}
 </section>
}

export function ReleasesPanel({nodes,releases,installer,refresh}:{nodes:Host[];releases:Releases;installer:string}&Refresh){
 const bi=useBi()
 const labels:Record<string,string>={pending:bi("در صف","Pending"),applied:bi("اعمال شد","Applied"),restored:bi("بازگردانی شد","Restored"),failed:bi("ناموفق","Failed"),expired:bi("منقضی شد","Expired")}
 return <div className="space-y-3 border-t border-[#6E6E6E]/30 pt-4">
  <strong>{bi("ارتقا و بازگشت عامل","Agent Upgrade And Rollback")}</strong>
  <p>{bi("روی لینوکس با systemd، یک بار دستور آماده‌سازی را روی نود دارای کنترلر ۰٫۶ اجرا کنید. دیدوان فقط بین فایل‌های موجود همان نود انتخاب می‌کند. تغییر نسخه کنترلر را دوباره راه‌اندازی می‌کند.","Run Staging Once On A Linux Systemd Node With A 0.6 Controller. Didvan Selects Local Files Only. Switching Restarts The Controller.")}</p>
  <CopyableField label={bi("آماده‌سازی بدون تغییر نسخه","Stage Without Switching")} value={installer+" -s -- --stage"}/>
  {nodes.map(node=>{
    const slot=releases[node.id]
    const target=slot?.current===slot?.latest?slot?.previous:slot?.latest
    return <div key={node.id} className="flex flex-wrap items-center justify-between gap-2"><strong>{node.name}</strong>
     {slot?<><bdi dir="ltr" className="font-mono">{slot.current}</bdi><Badge tone={slot.online?"blue":"grey"}>{slot.online?(labels[slot.result]||bi("آماده","Ready")):bi("آفلاین","Offline")}</Badge>
      {target&&<ConfirmAction label={(target===slot.latest?bi("ارتقا به ","Upgrade To "):bi("بازگشت به ","Rollback To "))+target} disabled={!slot.online||!!slot.target} description={bi("نشست‌های جاری ممکن است قطع شوند. در بازگشت، قابلیت‌های ۰٫۷ در دسترس نیستند.","Active Sessions May Disconnect. Rollback Disables 0.7 Features.")} run={async()=>{try{await post("/managed-tunnels/peers/"+node.id+"/release",{current:slot.current,target});await refresh()}catch(e){toast.error(String(e))}}}/>}</>:<span className="text-xs">{bi("آماده‌سازی نشده","Not Staged")}</span>}
    </div>
  })}
 </div>
}

export function ImportPanel({nodes,refresh,done}:{nodes:Host[];done:()=>void}&Refresh){
 const bi=useBi()
 const [first,setFirst]=useState(nodes[0]?.id??"")
 const [second,setSecond]=useState(nodes[1]?.id??"")
 const [rows,setRows]=useState<Awaited<ReturnType<typeof drafts>>>([])
 const [error,setError]=useState<string|null>(null)
 const [busy,setBusy]=useState(false)
 const options=nodes.map(n=>({value:n.id,label:n.name}))
 async function preview(raw:string){
  setRows([]);setError(null);setBusy(true)
  try{setRows(await drafts(raw,first,second))}
  catch{setError(bi("لینک، آدرس شنونده یا نگاشت معتبر نیست. فقط لینک‌های مستقیم و معکوس با مقصد محلی پذیرفته می‌شوند.","Check Links, Listener IP And Mappings. Only Direct Or Reverse Links With Local Targets Are Supported."))}
  finally{setBusy(false)}
 }
 return <div className="space-y-4 text-sm">
  <p className="leading-6">{bi("تا ۳۲ لینک نسخهٔ ۱ یا ۲ را یکجا کپی و در کادر زیر جای‌گذاری کنید. مرورگر لینک‌ها را محلی می‌خواند. فقط تنظیمات پورت به صورت غیرفعال در دیدوان ذخیره می‌شود. توکن قدیمی ارسال نمی‌شود.","Paste Up To 32 V1 Or V2 Links Together. Links Are Decoded Locally. Only Disabled Port Settings Are Saved. Existing Tokens Stay In The Browser.")}</p>
  <p>{bi("نود ورودی","Ingress Node")}</p><AppSelect options={options} value={first} onValueChange={x=>{setFirst(x);setRows([])}}/>
  <p>{bi("نود مقصد","Exit Node")}</p><AppSelect options={options} value={second} onValueChange={x=>{setSecond(x);setRows([])}}/>
  <Input type="password" dir="ltr" value="" readOnly autoComplete="off" disabled={busy||first===second} placeholder="backpack://…" onPaste={e=>{e.preventDefault();void preview(e.clipboardData.getData("text/plain"))}}/>
  <InlineAlert message={error}/>
  {rows.map((row,i)=><div key={i} className="space-y-2 border-t border-[#6E6E6E]/30 py-3"><strong>{row.name}</strong> · {row.reverse?bi("معکوس","Reverse"):bi("مستقیم","Direct")}<div dir="ltr" className="break-all font-mono text-xs">{row.endpoints[0]} · {row.maps.map(m=>(m.udp?"UDP ":"TCP ")+m.listen+" → "+m.target).join(", ")}</div></div>)}
  <Button disabled={!rows.length||busy||rows.some(r=>r.ingress!==first||r.exit!==second)} onClick={async()=>{setBusy(true);try{await post("/managed-tunnels/import",rows);await refresh();done();toast.success(bi("پیش‌نویس‌ها ذخیره شدند","Drafts Saved"))}catch(e){setError(String(e))}finally{setBusy(false)}}}>{bi("ذخیرهٔ غیرفعال","Save Disabled")} ({rows.length})</Button>
 </div>
}
