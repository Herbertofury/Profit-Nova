import { BACKUP_EXAMPLE } from './example.js'

const forbidden = /[\p{Cc}\p{Cs}\u2028\u2029\u202a-\u202e\u2066-\u2069]/u
const clean = text => text.replace(/[\r\n\t ]+/g, ' ').trim()
export const RIGHTS_DEFAULT = 'Use original or licensed material. Keep client names, account details and private files out of the recording.'
const fieldsToCheck = [['title',90],['audience',150],['objective',220],['rightsNote',240]]
export function checkLine(s,max) {
  return typeof s === 'string' && Boolean(s.trim()) && [...s].length <= max && !forbidden.test(s)
}
const starterShots = [
  { seconds:6, visual:'Open on the end result using a new, non-sensitive demonstration file or illustration.', narration:'Show what you are about to teach and what a finished result looks like.' },
  { seconds:15, visual:'Demonstrate the one essential action. Hold still long enough for each state to be read.', narration:'Give the shortest useful instruction. Name any preparation or constraint the viewer needs.' },
  { seconds:10, visual:'Return to the finished result and highlight the detail the viewer should check.', narration:'Explain how to check the result and what to do if it does not match.' },
]
const starterChecklist = [
  'Verify the tutorial with a clean example and no background explanation.',
  'Check the steps lead to the promised result.',
  'Use original or licensed footage. Remove private names, paths, and account details.',
  'Review captions and the printable before sharing.',
]
export function makePlan(fields) {
  const safe = {
    title:clean(fields.title), audience:clean(fields.audience), objective:clean(fields.objective),
    rightsNote:clean(fields.rightsNote) || RIGHTS_DEFAULT, syntheticMediaReview:fields.syntheticMediaReview === true
  }
  for (const [name,length] of fieldsToCheck) {
    if (!checkLine(safe[name], length)) throw new RangeError(`${name}: use one nonempty plain-text line of up to ${length} characters.`)
  }
  const sample = ['title','audience','objective'].every(k=>safe[k]===BACKUP_EXAMPLE[k])
  return {
    schemaVersion:1, ...safe,
    shots:(sample?BACKUP_EXAMPLE.shots:starterShots).map(s=>({...s})),
    checklist:[...(sample?BACKUP_EXAMPLE.checklist:starterChecklist)]
  }
}
export function makeBrief(plan) {
  const { title, audience, objective, rightsNote, syntheticMediaReview, shots, checklist } = plan
  return [
    `# ${title}`, '',
    '## Who this helps', audience, '',
    '## What they leave with', objective, '',
    '## Shot list',
    ...shots.map(s=>`- ${s.seconds}s · ${s.visual}\n  Narration: ${s.narration}`), '',
    '## Check before sharing', ...checklist.map(s=>`- [ ] ${s}`), '',
    '## Rights and review', rightsNote,
    `Synthetic media review: ${syntheticMediaReview?'flagged':'not flagged'}`, ''
  ].join('\n')
}
export function safeFileName(title) {
  return clean(title).normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 64).replace(/-$/, '') || 'profit-nova-brief'
}

if (typeof document !== 'undefined') {
  const byId = id => document.getElementById(id)
  byId('print-page')?.addEventListener('click', () => window.print())
  if (byId('print-page')) byId('print-page').hidden = false
  const form = byId('brief-form')
  if (form) {
    const [title, audience, objective, rights, synthetic, brief, status, md, json] =
      ['name','audience','outcome','rights','synthetic','brief','studio-status','download-md','download-json'].map(byId)
    let plan = null
    const inputs = { title, audience, objective, rightsNote:rights }
    const readFields = () => ({ title:title.value, audience:audience.value, objective:objective.value, rightsNote:rights.value, syntheticMediaReview:synthetic.checked })
    function setExportState() {
      md.disabled = !brief.value.trim()
      json.disabled = !plan
    }
    for (const input of Object.values(inputs)) input.addEventListener('input', () => input.setCustomValidity(''))
    byId('use-sample').addEventListener('click', () => {
      for (const [key,input] of Object.entries(inputs)) {
        input.value = BACKUP_EXAMPLE[key]
        input.setCustomValidity('')
      }
      synthetic.checked = BACKUP_EXAMPLE.syntheticMediaReview
      status.textContent = 'Backup spot-check loaded. Generate when you’re ready to replace the preview.'
    })
    form.addEventListener('submit', event => {
      event.preventDefault()
      const fields = readFields()
      for (const [key, max] of fieldsToCheck) {
        const value = clean(fields[key]) || (key === 'rightsNote' ? RIGHTS_DEFAULT : '')
        if (!checkLine(value, max)) {
          inputs[key].setCustomValidity(`Enter one plain-text line up to ${max} characters.`)
          inputs[key].reportValidity()
          return
        }
      }
      plan = makePlan(fields)
      brief.value = makeBrief(plan)
      setExportState()
      brief.focus()
      brief.setSelectionRange(0,0)
      status.textContent = 'Brief generated. You can edit the Markdown or download the structured plan.'
    })
    brief.addEventListener('input', setExportState)
    function download(type) {
      const structured = type === 'json'
      if (structured ? !plan : !brief.value.trim()) return
      const heading = brief.value.match(/^#\s+([^\r\n]+)/m)?.[1]
      const titleForFile = structured ? plan.title : heading || plan?.title || title.value
      const data = structured ? JSON.stringify(plan, null, 2) + '\n' : brief.value
      const blob = new Blob([data], { type:structured ? 'application/json;charset=utf-8' : 'text/markdown;charset=utf-8' })
      const url = URL.createObjectURL(blob)
      const link = document.createElement('a')
      link.href = url
      link.download = `${safeFileName(titleForFile)}.${structured?'json':'md'}`
      document.body.append(link)
      link.click()
      link.remove()
      setTimeout(() => URL.revokeObjectURL(url), 1000)
      status.textContent = `${structured?'JSON plan':'Markdown draft'} download prepared.`
    }
    md.addEventListener('click', () => download('md'))
    json.addEventListener('click', () => download('json'))
    setExportState()
  }
}
