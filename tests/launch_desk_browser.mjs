import assert from 'node:assert/strict'
import fs from 'node:fs'
import vm from 'node:vm'

const source=fs.readFileSync(new URL('../docs/assets/launch-desk.js',import.meta.url),'utf8')
const html=fs.readFileSync(new URL('../docs/launch-desk.html',import.meta.url),'utf8')
const ids=['price','rate','fixed','receipt-date','receipt-amount','receipt-verified','save-local','export-local','import-local','import-file','clear-local','gate-progress','platform-fee','processor-fee','net','forecast-note','receipt-state','local-status']
const gateNames=['prepare','offer','provider','unlisted','delivery','live']
const key='profit-nova:launch-desk:v1'
class Control {
  constructor(){this.value='';this.textContent='';this.checked=false;this.disabled=true;this.listeners=new Map();this.files=[];this.clicks=0}
  addEventListener(type,fn){this.listeners.set(type,fn)}
  async fire(type){await this.listeners.get(type)?.()}
  click(){this.clicks++;return this.fire('click')}
}
async function setup(initial=null,denied=false,initialClock=null){
  const controls=Object.fromEntries(ids.map(id=>[id,new Control()]))
  const gates=gateNames.map(gate=>Object.assign(new Control(),{dataset:{gate}}))
  const storage=new Map(initial===null?[]:[[key,initial]]),confirmations=[]
  let confirmation=true,capturedBlob,clock=initialClock
  class FixtureDate extends Date {
    constructor(...args){super(...(args.length?args:clock===null?[]:[clock]))}
  }
  const docEvents=new Map()
  const document={getElementById:id=>controls[id],querySelectorAll:()=>gates,body:{append(){}},addEventListener:(type,fn)=>docEvents.set(type,fn),createElement:()=>({click(){},remove(){}})}
  const localStorage={
    getItem:k=>{if(denied)throw Error('denied');return storage.get(k)??null},
    setItem:(k,v)=>{if(denied)throw Error('denied');storage.set(k,v)},
    removeItem:k=>{if(denied)throw Error('denied');storage.delete(k)},
  }
  const context=vm.createContext({Date:FixtureDate,document,localStorage,window:{confirm:message=>{confirmations.push(message);return confirmation}},Blob,URL:{createObjectURL:blob=>{capturedBlob=blob;return 'blob:fixture'},revokeObjectURL(){}},setTimeout:()=>0})
  const mod=new vm.SourceTextModule(source,{context})
  await mod.link(()=>{throw Error('Unexpected import')});await mod.evaluate()
  return {controls,gates,storage,confirmations,ns:mod.namespace,allow:value=>{confirmation=value},
    clock:value=>{clock=value},
    visible:()=>docEvents.get('visibilitychange')?.(),
    async set(id,value){controls[id].value=value;await controls[id].fire('input')},
    async choose(file){controls['import-file'].files=[file];controls['import-file'].value='fixture.json';await controls['import-file'].fire('change')},
    async exported(){await controls['export-local'].click();return JSON.parse(await capturedBlob.text())},
    snapshot:()=>({values:ids.slice(0,5).map(id=>controls[id].value),verified:controls['receipt-verified'].checked,gates:gates.map(g=>g.checked)}),
  }
}
const file=raw=>({size:Buffer.byteLength(raw),text:async()=>raw})
const authored=await setup()
await authored.set('price','7.00');await authored.set('rate','2.50');await authored.set('fixed','0.30')
await authored.set('receipt-date','2025-01-15');await authored.set('receipt-amount','12.34')
authored.controls['receipt-verified'].checked=true;await authored.controls['receipt-verified'].fire('input')
authored.gates[0].checked=true;await authored.gates[0].fire('input')
const original=await authored.exported(),bytes=JSON.stringify(original)
assert.deepEqual(original.forecast,{priceCents:700,processorRateBps:250,processorFixedCents:30})
assert.equal(original.receipt.amountCents,1234)
assert.equal(original.gates[0],'prepare')

const target=await setup(bytes)
assert.equal(target.controls['import-local'].disabled,false,'the actual import control must be usable')
assert.match(html,/id="import-local"/)
assert.match(html,/id="import-file"[^>]*type="file"[^>]*hidden/)
await target.controls['import-local'].click()
assert.equal(target.controls['import-file'].clicks,1)
await target.set('price','9.00')
const before=target.snapshot(),stored=target.storage.get(key)
target.allow(false);await target.choose(file(bytes))
assert.deepEqual(target.snapshot(),before)
assert.equal(target.storage.get(key),stored)
target.allow(true);await target.choose(file(bytes))
assert.equal(target.controls['price'].value,'7.00')
assert.equal(target.controls['receipt-date'].value,'2025-01-15')
assert.equal(target.controls['receipt-amount'].value,'12.34')
assert.equal(target.controls['receipt-verified'].checked,false)
assert.equal(target.gates[0].checked,true)
assert.match(target.controls['receipt-state'].textContent,/Not recorded/)
assert.equal(target.storage.get(key),stored,'import must not write browser storage')
assert.equal(target.controls['import-file'].value,'')
assert.equal((await target.exported()).receipt,null,'imported payout is not a new attestation')
await target.controls['save-local'].click()
assert.equal(JSON.parse(target.storage.get(key)).receipt,null)
target.controls['receipt-verified'].checked=true;await target.controls['receipt-verified'].fire('input')
await target.controls['save-local'].click()
assert.deepEqual(JSON.parse(target.storage.get(key)),original)
console.log('PASS actual export/import, cancellation, explicit save and payout recheck')

const stable=target.snapshot(),stableBytes=target.storage.get(key),confirmCount=target.confirmations.length
for(const bad of ['not-json',JSON.stringify({...original,schemaVersion:2}),JSON.stringify({...original,gates:['prepare','prepare']}),JSON.stringify({...original,forecast:{...original.forecast,processorRateBps:10001}}),JSON.stringify({...original,receipt:{...original.receipt,accountId:'unexpected'}}),JSON.stringify({...original,receipt:{...original.receipt,date:'9999-01-01'}})]){
  await target.choose(file(bad))
  assert.deepEqual(target.snapshot(),stable)
  assert.equal(target.storage.get(key),stableBytes)
  assert.match(target.controls['local-status'].textContent,/Import refused/)
}
await target.choose({size:16385,text:async()=>{assert.fail('oversized file must not be opened')}})
assert.equal(target.confirmations.length,confirmCount)
assert.deepEqual(target.snapshot(),stable)
assert.equal(target.storage.get(key),stableBytes)
console.log('PASS malformed, unknown, contradictory and oversized files preserve notes')

const newer={...original,forecast:{...original.forecast,priceCents:1100},receipt:null}
let finish
const delayed=target.choose({size:bytes.length,text:()=>new Promise(resolve=>{finish=resolve})})
await target.choose(file(JSON.stringify(newer)))
finish(bytes);await delayed
assert.equal(target.controls['price'].value,'11.00')
assert.equal(target.controls['receipt-date'].value,'')
assert.equal(target.storage.get(key),stableBytes)
let finishCleared
const late=target.choose({size:bytes.length,text:()=>new Promise(resolve=>{finishCleared=resolve})})
await target.controls['clear-local'].click()
finishCleared(bytes);await late
assert.equal(target.controls['price'].value,'')
assert.equal(target.storage.has(key),false)
console.log('PASS latest import wins; clear invalidates late reads')

const blocked=await setup(null,true)
await blocked.choose(file(bytes))
assert.equal(blocked.controls['price'].value,'7.00')
assert.equal(blocked.controls['receipt-verified'].checked,false)
assert.equal((await blocked.exported()).forecast.priceCents,700)
await blocked.controls['save-local'].click()
assert.match(blocked.controls['local-status'].textContent,/Browser saving is unavailable/)
console.log('PASS in-tab import/export works without browser storage')

const rollover=await setup(null,false,new Date(2025,11,31,23,59).getTime())
const dateControl=rollover.controls['receipt-date']
assert.equal(dateControl.max,'2025-12-31')
await rollover.set('receipt-date','2025-12-31');await rollover.set('receipt-amount','12.34')
rollover.controls['receipt-verified'].checked=true;await rollover.controls['receipt-verified'].fire('input')
rollover.clock(new Date(2026,0,1,0,1).getTime())
await dateControl.fire('focus')
assert.equal(dateControl.max,'2026-01-01')
assert.equal(rollover.controls['receipt-verified'].checked,true)
assert.match(rollover.controls['receipt-state'].textContent,/received on 2025-12-31/)
await rollover.set('receipt-date','2026-01-01')
assert.equal(rollover.controls['receipt-verified'].checked,false)
rollover.controls['receipt-verified'].checked=true;await rollover.controls['receipt-verified'].fire('input')
assert.equal((await rollover.exported()).receipt.date,'2026-01-01')
rollover.clock(new Date(2025,11,31,23,59).getTime())
rollover.visible()
assert.equal(dateControl.max,'2025-12-31')
assert.match(rollover.controls['receipt-state'].textContent,/Not recorded/)
assert.equal((await rollover.exported()).receipt,null)
assert.equal(rollover.storage.has(key),false)
rollover.clock(new Date(2026,0,1,0,1).getTime())
await dateControl.fire('pointerdown')
assert.equal(dateControl.max,'2026-01-01')
rollover.clock(new Date(2026,0,2,0,1).getTime())
await dateControl.fire('keydown')
assert.equal(dateControl.max,'2026-01-02')
console.log('PASS receipt date refresh on local midnight and clock correction without storage writes')
