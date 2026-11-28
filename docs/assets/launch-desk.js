export const GATES = ['prepare','offer','provider','unlisted','delivery','live']
export const STORAGE_KEY = 'profit-nova:launch-desk:v1'
const usd = new Intl.NumberFormat('en-US',{style:'currency',currency:'USD'})
const upperPrice = 99999999, upperFixed = 999999, upperRate = 10000
export function parseDecimal(text, max) {
  const normalized = String(text).trim().replace(',','.')
  if (!/^(?:\d{1,6}(?:\.\d{0,2})?|\.\d{1,2})$/.test(normalized)) return null
  const [whole, fraction = ''] = normalized.split('.')
  const n = Number(whole) * 100 + Number(fraction.padEnd(2,'0'))
  return n <= max ? n : null
}
export function estimate(price, rate, fixed) {
  if (!Number.isInteger(price) || price <= 0 || price > upperPrice) return null
  const platform = Math.round(price * 500 / 10000)
  const processor = Number.isInteger(rate) && rate >= 0 && rate <= upperRate &&
    Number.isInteger(fixed) && fixed >= 0 && fixed <= upperFixed
    ? Math.round(price * rate / 10000) + fixed : null
  return {platform, processor, net:processor === null ? null : price-platform-processor}
}
export function isDate(text) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text)) return false
  const date = new Date(text+'T00:00:00Z')
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0,10) === text
}
function todayLocal() {
  const date=new Date()
  return [date.getFullYear(),date.getMonth()+1,date.getDate()].map((n,i)=>String(n).padStart(i===0?4:2,'0')).join('-')
}
export function ownerCheckedReceipt(date, amount, confirmed, today = todayLocal()) {
  if (confirmed !== true || !isDate(date) || date > today || !Number.isInteger(amount) || amount <= 0 || amount > upperPrice) return null
  return { date, amountCents:amount, source:'owner-reported, owner-checked received payout' }
}
export function selectedGates(keys) {
  return Array.isArray(keys) ? GATES.filter(gate=>keys.includes(gate)) : []
}
export function cleanSaved(value) {
  if (value?.schemaVersion !== 1 || value.currency !== 'USD') return null
  const f = value.forecast || {}
  const bounded = (n,max) => Number.isInteger(n) && n>=0 && n<=max ? n : null
  const receipt = value.receipt || {}
  return {
    schemaVersion:1, currency:'USD', gates:selectedGates(value.gates),
    forecast:{ priceCents:bounded(f.priceCents,upperPrice), processorRateBps:bounded(f.processorRateBps,upperRate), processorFixedCents:bounded(f.processorFixedCents,upperFixed) },
    receipt:ownerCheckedReceipt(receipt.date,receipt.amountCents,receipt.source === 'owner-reported, owner-checked received payout')
  }
}
if (typeof document !== 'undefined') {
  const id = name => document.getElementById(name)
  const gates = Array.from(document.querySelectorAll('[data-gate]'))
  const [price,rate,fixed,when,amount,verified] = ['price','rate','fixed','receipt-date','receipt-amount','receipt-verified'].map(id)
  const [save,exportNotes,clear] = ['save-local','export-local','clear-local'].map(id)
  const [progress,platform,processor,net,note,actual,status] = ['gate-progress','platform-fee','processor-fee','net','forecast-note','receipt-state','local-status'].map(id)
  const money = cents => usd.format(cents / 100)
  const decimal = cents => cents === null ? '' : (cents / 100).toFixed(2)
  const fields = [price,rate,fixed,when,amount,verified,...gates]
  const defaultNote = note.textContent
  when.max = todayLocal()
  const record = () => {
    const priceCents=parseDecimal(price.value,upperPrice), processorRateBps=parseDecimal(rate.value,upperRate), processorFixedCents=parseDecimal(fixed.value,upperFixed)
    return { schemaVersion:1, currency:'USD', gates:gates.filter(g=>g.checked).map(g=>g.dataset.gate),
      forecast:{priceCents,processorRateBps,processorFixedCents},
      receipt:ownerCheckedReceipt(when.value,parseDecimal(amount.value,upperPrice),verified.checked)
    }
  }
  function render() {
    const state=record()
    progress.value=`${state.gates.length} / ${GATES.length} checked`
    const { priceCents,processorRateBps,processorFixedCents }=state.forecast
    const result=estimate(priceCents,processorRateBps,processorFixedCents)
    platform.textContent=result ? money(result.platform) : 'Not calculated'
    processor.textContent=result?.processor != null ? money(result.processor) : 'Unknown'
    net.textContent=result?.net != null ? money(result.net) : 'Not calculated'
    note.textContent =
      price.value.trim() && !result ? 'Enter a positive price with up to two decimal places.' :
      result && ((rate.value.trim() && processorRateBps===null) || (fixed.value.trim() && processorFixedCents===null)) ?
        'Enter a rate from 0–100% and a nonnegative fixed fee, each with up to two decimal places.' : defaultNote
    actual.textContent = state.receipt ? `${money(state.receipt.amountCents)} received on ${state.receipt.date}. Owner reported.` :
      (when.value || amount.value.trim() || verified.checked ? 'Not recorded. Enter a valid received date and amount, then check against your records.' : 'No payout recorded.')
  }
  function hydrate(state) {
    const {forecast:f,receipt:r} = state || {forecast:{priceCents:null,processorRateBps:null,processorFixedCents:null},receipt:null}
    gates.forEach(g=>{ g.checked=Boolean(state?.gates.includes(g.dataset.gate)) })
    price.value=decimal(f.priceCents);rate.value=decimal(f.processorRateBps);fixed.value=decimal(f.processorFixedCents)
    when.value=r?.date || '';amount.value=decimal(r?.amountCents ?? null);verified.checked=Boolean(r)
    render()
  }
  for(const el of fields) el.addEventListener('input',()=>{
    if (el === when || el === amount) verified.checked=false
    if (status.textContent) status.textContent=''
    render()
  })
  for(const btn of [save,exportNotes,clear]) btn.disabled=false
  try {
    const saved=cleanSaved(JSON.parse(localStorage.getItem(STORAGE_KEY)))
    if(saved) {
      hydrate(saved)
      status.textContent='Loaded notes saved in this browser.'
    } else render()
  } catch {
    render()
    status.textContent='Local storage unavailable. You can still export your notes.'
  }
  save.addEventListener('click',()=>{
    try {
      localStorage.setItem(STORAGE_KEY,JSON.stringify(record()))
      status.textContent='Saved in this browser only. Unconfirmed payouts are not saved.'
    } catch {
      status.textContent='Browser saving is unavailable. Use Export notes instead.'
    }
  })
  exportNotes.addEventListener('click',()=>{
    const blob=new Blob([JSON.stringify(record(),null,2)+'\n'],{type:'application/json'})
    const url=URL.createObjectURL(blob), a=document.createElement('a')
    a.href=url;a.download='profit-nova-launch-notes.json'
    document.body.append(a);a.click();a.remove()
    setTimeout(()=>URL.revokeObjectURL(url),1000)
    status.textContent='Export prepared. Unconfirmed payouts are not included.'
  })
  clear.addEventListener('click',()=>{
    if(!window.confirm('Clear the checklist, forecast and payout notes from this tab and this browser? Exported files are not affected.')) return
    try { localStorage.removeItem(STORAGE_KEY) } catch {
      hydrate(null)
      status.textContent='Cleared this tab. Browser storage could not be reached.'
      return
    }
    hydrate(null)
    status.textContent='Local notes cleared.'
  })
}
