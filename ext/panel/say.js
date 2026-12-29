// Reads "every weekday at 8 look at the status page" with rules, no model: when it runs, what starts it, and what is left to do.
// It says what it took for granted, and which words about time it did not understand. It never drops one of them silently.

const DAYS = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday']
const MONTHS = ['january', 'february', 'march', 'april', 'may', 'june', 'july', 'august', 'september', 'october', 'november', 'december']
const NUMBERS = { a: 1, an: 1, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10, eleven: 11, twelve: 12, fifteen: 15, twenty: 20, thirty: 30, half: 0.5 }
const PARTS = { morning: [8, 0], lunchtime: [12, 0], lunch: [12, 0], afternoon: [14, 0], evening: [18, 0], night: [21, 0] }
const SECONDS = { s: 1, m: 60, h: 3600, d: 86400, w: 604800 }

const DAY = '(?:mon|tue|tues|wed|weds|wednes|thu|thur|thurs|fri|sat|satur|sun)(?:day)?s?'
const SET = '(?:(?:the|a) week ?ends?|during the week|week ?days?|(?:work|working|business) ?days?|week ?ends?)'
const AND = '(?:\\s*,\\s*(?:and\\s+)?|\\s*&\\s*|\\s+and\\s+)'
const NUMBER = `(?:\\d+|${Object.keys(NUMBERS).filter(n => n !== 'half').join('|')})`
const CLOCK = '(?:noon|midday|midnight|(?:[01]\\d|2[0-3])[0-5]\\d(?!\\d)|(?:[01]?\\d|2[0-4])(?:[:.h][0-5]\\d)?(?!\\d)(?:\\s*[ap]\\.?m\\b\\.?)?(?:\\s*o[’\']?clock)?(?:\\s+in the (?:morning|afternoon|evening)\\b|\\s+at night\\b)?)'
// These need no "at" beside a day: "3 pm", "15:00", "0700". A year doesn't count.
const SURE = '(?:noon|midday|midnight|(?:[01]?\\d|2[0-4])[:.][0-5]\\d(?:\\s*[ap]\\.?m\\b\\.?)?|(?:1[0-2]|0?\\d)\\s*(?:[ap]\\.?m\\b\\.?|o[’\']?clock\\b)|(?:[01]\\d|2[0-3])[0-5]\\d(?<!20[2-9]\\d)(?<!19\\d\\d)(?![\\d.]))'
// "at 8" is a time, "at 3 pages" isn't.
const ENDS = '(?!\\s*(?:%|(?:pages?|sites?|items?|tabs?|files?|things?|places?|shops?|of|or more)\\b))'
const AT = `(?:at|@|by|around)\\s+(${CLOCK}(?:${AND}(?:at\\s+)?${CLOCK}${ENDS})*)${ENDS}`
const PART = `(?:(?:in|at|during|on)\\s+(?:the\\s+)?|this\\s+)?(${Object.keys(PARTS).join('|')})s?`
const MONTH = MONTHS.map(m => `${m.slice(0, 3)}(?:${m.slice(3)})?`).join('|')
const DATES = `(\\d{1,2}(?:st|nd|rd|th)?(?:${AND}(?:the\\s+)?\\d{1,2}(?:st|nd|rd|th))*)`
const re = text => new RegExp(text, 'i')

const day = word => DAYS.findIndex(d => d.startsWith(word.toLowerCase().slice(0, 3)))
const count = word => (/^\d+$/.test(word) ? +word : NUMBERS[word.toLowerCase()])
const two = n => String(n).padStart(2, '0')
const list = names => (names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names[0])
const big = s => s.charAt(0).toUpperCase() + s.slice(1)
// One formatter for all: making it is what takes the time.
const CLOCKS = new Intl.DateTimeFormat([], { hour: 'numeric', minute: '2-digit' })
export const clock = (h, m) => CLOCKS.format(new Date(2000, 0, 1, h, m))

/** "8", "8:30 pm", "noon" → { h, m, bare }. Null when there is no such time. */
function time(text) {
  const t = text.toLowerCase()
  if (/\bnoon|midday/.test(t)) return { h: 12, m: 0 }
  if (/midnight/.test(t)) return { h: 0, m: 0 }
  const [, hour, minute = '0'] = t.match(/(\d\d)(\d\d)/) || t.match(/(\d+)(?:[:.h](\d\d))?/)
  let h = +hour
  const early = /\ba\.?m|\da\.?m|morning/.test(t)
  const late = !early && /\bp\.?m|\dp\.?m|afternoon|evening|night/.test(t)
  if ((late || early) && (h < 1 || h > 12) && !/in the|at night/.test(t)) return null
  if (late && h < 12) h += 12
  if (early && h === 12) h = 0
  if (h === 24) h = 0
  return h > 23 ? null : { h, m: +minute, bare: !late && !early && !/^0|[:.h]|\d{4}/.test(t) }
}

/**
 * The time words in a text. Gives { schedule, start, once, rest, assumed, unclear }: `schedule` in words the daemon takes, `start` when the
 * first run has a moment of its own, `rest` the text without them, `assumed` what he didn't say, `unclear` what can't be used, and why.
 */
export function when(text, now = new Date()) {
  const own = text.trim().match(/^((?:[\d*][\d,*/-]*\s+){4}[\d*][\d,*/-]*)(?:\s+(.*))?$/)
  if (own) return { schedule: own[1].replace(/\s+/g, ' '), start: null, once: false, rest: own[2] || '', assumed: [], unclear: [] }
  // "half past nine" → "9:30"
  let rest = ` ${text} `.replace(/\b(half|(?:a )?quarter) (past|to) (\d{1,2}|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)\b/gi, (_, part, way, hour) => {
    const h = count(hour)
    return way.toLowerCase() === 'to' ? `${(h + 10) % 12 + 1}:45` : `${h}:${/half/i.test(part) ? 30 : 15}`
  }).replace(/(:\d\d) tonight\b/i, '$1 pm today').replace(/\bat (\d+:\d\d) pm today/i, 'today at $1 pm')
  const assumed = []
  const unclear = []
  const take = pattern => {
    const m = rest.match(re(pattern))
    if (m) rest = `${rest.slice(0, m.index)}\u0001${rest.slice(m.index + m[0].length)}`
    return m
  }
  const no = (words, why) => unclear.push({ words: words.replace(/\u0001/g, ' ').replace(/\s+/g, ' ').trim().replace(/[,.;:]$/, ''), why })
  const EACH = '(?:every|each)\\s+'

  // What the daemon has no way to do comes first, so that no half of it is taken for something else.
  for (const [pattern, why] of [
    [`\\b(?:on\\s+)?(?:the\\s+|${EACH})?(?:first|second|third|fourth|last|1st|2nd|3rd|4th)\\s+(?:${DAY}|week ?day|working day|business day|week ?end)\\b(?:\\s+(?:of|in)\\s+(?:the|every|each)\\s+(?:month|quarter|year))?`, 'It can’t count weekdays in a month. Use a date, like “on the 1st”.'],
    [`\\b(?:on\\s+)?(?:the\\s+)?(?:last day|end)\\s+of\\s+(?:the|every|each)\\s+(?:month|quarter|year)\\b`, 'It can’t find the last day of a month. Use a date, like “on the 28th”.'],
    [`\\b(?:twice|thrice|(?:${NUMBER}|several|a few|a couple of)\\s+times)\\s+(?:a|an|per|each|every)\\s+(?:hour|day|week|month|year)\\b(?!\\s*,?\\s*at\\s+\\d)`, 'Say at which times, like “every day at 8 and 17”.'],
    [`\\b(?:except|excluding|apart from|but not)\\s+(?:for\\s+)?(?:on\\s+|in\\s+|at\\s+)?(?:the\\s+)?(?:(?:public|bank|school)\\s+)?(?:holidays?|vacations?|(?:${MONTH})|\\d+(?:st|nd|rd|th)?)\\b(?:${AND}holidays?\\b)*`, 'It can’t leave days out. Name the days it should run.'],
    [`(?<!${DAY}\\s*)\\b(?:until|till|through|starting|beginning|from)\\s+(?:on\\s+)?(?:next\\s+|the end of\\s+)?(?:tomorrow|week|month|year|${DAY}|(?:${MONTH})(?:\\s+\\d{1,2})?|\\d{1,2}(?:st|nd|rd|th)?\\s+(?:of\\s+)?(?:${MONTH}))\\b(?!\\s*(?:to|-|–|through|till?|until)\\s)`, 'It starts when you turn it on and goes on until you pause it.'],
    [`\\b(?:at\\s+)?(?:random(?:ly)?|now and then|once in a while|from time to time|regularly|often|sometimes|occasionally)\\b(?=[\\s,]|$)`, 'Say how often, like “every 2 hours”.'],
    [`\\b(?:on|at|by|every|each)\\s+(?:new year[’']?s?(?:[’']?s? (?:day|eve))?|christmas(?: (?:day|eve))?|easter(?: (?:sunday|monday))?|thanksgiving|halloween)\\b`, 'Give the date, like “on 24 December”.'],
    [`\\b(?:at\\s+|before\\s+|after\\s+)(?:sunrise|sunset|dawn|dusk|breakfast|dinner|work)\\b`, 'Give a time, like “at 18:00”.'],
  ]) for (let m; (m = take(pattern)); ) no(m[0], why)

  let every = 0 // seconds, for what is counted and not on the calendar
  let days = null // of the week
  let dates = null // of the month
  let months = null
  let calendar = false
  let moment = null // the one day it runs
  let night = false
  let onePart = null
  let m

  if ((m = take(`\\b(?:(?:on\\s+)?(?:the\\s+)?)${DATES.replace('(?:st|nd|rd|th)?', '(?:st|nd|rd|th)')}\\s+(?:day\\s+)?(?:of|in)\\s+(?:the|every|each)\\s+month\\b`))) {
    dates = [...new Set(m[1].match(/\d+/g).map(Number))]
    calendar = true
  }
  const without = take(`\\s*,?\\s*\\b(?:except|excluding|apart from|but not)\\s+(?:for\\s+)?(?:on\\s+)?(${SET}|${DAY}(?:(?:${AND}|\\s+or\\s+)${DAY}\\b)*)(?=\\W|$)`)
  const some = (text, unit) => (every = Math.round(count(text) * SECONDS[unit]))
  // "every other Tuesday", "fortnightly on Friday"
  if ((m = take(`\\b${EACH}(?:other|second|2nd|alternate)\\s+(day|week|${DAY})\\b`))) {
    every = (m[1].toLowerCase() === 'day' ? 2 : 14) * 86400
    if (!/^(day|week)$/i.test(m[1])) days = [day(m[1])]
  } else if (take('\\b(?:fortnightly|bi-?weekly|(?:every|each) fortnight|once (?:a|every) fortnight)\\b')) every = 14 * 86400
  else if ((m = take(`\\b(?:${EACH}|once (?:every|in)\\s+)half(?: an?)?[ -]hour\\b|\\b(?:half-hourly)\\b`))) every = 1800
  else if ((m = take(`\\b(?:${EACH}|once every\\s+)(?:quarter(?: of an)? hour)\\b`))) every = 900
  else if ((m = take(`\\b(?:${EACH}|once every\\s+)(${NUMBER})\\s*-?\\s*(s|secs?|seconds?|m|mins?|minutes?|h|hrs?|hours?|d|days?|w|wks?|weeks?)\\b`))) some(m[1], m[2][0].toLowerCase())
  else if ((m = take(`\\b(?:${EACH}|once every\\s+)(${NUMBER})\\s+(months?|years?|quarters?)\\b`))) no(m[0], 'It can’t count months. Use a date, like “on the 1st”.')
  else if ((m = take(`\\b(?:(?:${EACH}|(?:once|one time) (?:a|an|per|every|each) )(second|minute|hour)|(hour)ly)\\b`))) every = SECONDS[(m[1] || m[2])[0].toLowerCase()]
  else if ((m = take(`\\b(?:(?:${EACH}|(?:once|one time) (?:a|per|every|each) )(year)|(year)ly|(annual)ly)\\b`))) {
    calendar = months = 'year'
  } else if ((m = take(`\\b(?:(?:${EACH}|(?:once|one time) (?:a|per|every|each) )quarter|quarterly)\\b`))) {
    calendar = true
    months = [1, 4, 7, 10]
    dates = [1]
    assumed.push('Quarters start in January, April, July and October.')
  } else if ((m = take(`\\b(?:(?:${EACH}|(?:once|one time) (?:a|per|every|each) )month|monthly)\\b`))) calendar = 'month'
  else if ((m = take(`\\b(?:(?:${EACH}|(?:once|one time) (?:a|per|every|each) )week|weekly)\\b`))) calendar = 'week'
  else if ((m = take(`\\b${EACH}(?=(?:${Object.keys(PARTS).join('|')})\\b)|^\\s*(?:in the\\s+)?(?=(?:morning|afternoon|evening|night)s\\b)`))) calendar = true
  else if ((m = take(`\\b(?:(?:${EACH}(?:single\\s+)?|(?:once|one time|twice|\\w+ times) (?:a|per|every|each) )day|daily|nightly)\\b`))) {
    calendar = true
    night = /nightly/i.test(m[0])
  }

  // "every weekday", "Monday to Friday", "on Mondays and Thursdays"
  const several = `${DAY}\\s*(?:to|-|–|through|thru|till|until)\\s*${DAY}|${DAY}(?:(?:${AND}|\\s+or\\s+)(?:on\\s+|every\\s+)?${DAY}\\b)*`
  if ((m = take(`\\b(?:(on|only on|only|every|each|next|this)\\s+|from\\s+)?(${SET}|${several})(?=\\W|\\u0001|$)(?!\\s+(?:page|times|edition|night live)\\b)`))) {
    const [all, how = '', named] = m
    const words = named.toLowerCase()
    const recurs = /every|each/i.test(how) || every || calendar || /s$/.test(words) || re(`\\u0001\\s*(?:morning|afternoon|evening|night)s\\b`).test(rest) || /^(work|week|business|during|(the|a) week)/.test(words) || /\b(to|through|thru|till|until)\b|-|–/.test(words) || re(`${DAY}(?:${AND}|\\s+or\\s+)`).test(words)
    const first = text.trim().toLowerCase().startsWith(all.trim().toLowerCase())
    if (!recurs && !how && !first && !re(`\\u0001\\s*,?\\s*(?:${AT}|${PART}|${SURE})|${SURE}\\s*,?\\s*\\u0001`).test(rest)) rest = rest.replace('\u0001', () => all) // "compare it with Monday"
    else {
      const found = words.match(new RegExp(DAY, 'g')) || []
      if (/week ?end/.test(words)) days = [6, 0]
      else if (/^(work|week|business|during)/.test(words)) days = [1, 2, 3, 4, 5]
      else if (found.length === 2 && re(`${DAY}\\s*(?:to|-|–|through|thru|till|until)`).test(words)) {
        days = [day(found[0])]
        while (days.at(-1) !== day(found[1])) days.push((days.at(-1) + 1) % 7)
      } else days = [...new Set(found.map(day))]
      if (!recurs) {
        moment = new Date(now.getFullYear(), now.getMonth(), now.getDate() + ((days[0] - now.getDay() + 7) % 7))
        assumed.push(`Only this once. Write “every ${big(DAYS[days[0]])}” for each week.`)
        days = null
      } else calendar ||= !every
    }
  }
  if (without) {
    const off = /week ?end/i.test(without[1]) ? [0, 6] : /^(work|week|business)/i.test(without[1]) ? [1, 2, 3, 4, 5] : without[1].match(new RegExp(DAY, 'gi')).map(day)
    days = (days || [0, 1, 2, 3, 4, 5, 6]).filter(d => !off.includes(d))
    if (!days.length || calendar === 'month' || moment || every >= 86400) no(without[0], 'There is no day left for it.')
    else if (!every) calendar = true
  }
  // "on the 1st and 15th", "on 5 January"
  if ((m = take(`\\b(?:on\\s+|every\\s+|each\\s+)?(?:the\\s+)?(?:(\\d{1,2})(?:st|nd|rd|th)?\\s+(?:of\\s+)?(${MONTH})|(${MONTH})\\s+(?:the\\s+)?(\\d{1,2})(?:st|nd|rd|th)?)\\b(?!:)(?:,?\\s+(20\\d\\d))?`))) {
    const [date, month] = [+(m[1] || m[4]), MONTHS.findIndex(x => x.startsWith((m[2] || m[3]).toLowerCase().slice(0, 3)))]
    if (/every|each/i.test(m[0]) || months === 'year') [calendar, dates, months] = [true, [date], [month + 1]]
    else {
      moment = new Date(+m[5] || now.getFullYear(), month, date)
      if (!m[5] && moment < new Date(now.getFullYear(), now.getMonth(), now.getDate())) moment.setFullYear(moment.getFullYear() + 1)
      if (moment.getMonth() !== month || moment - now > 366 * 86400_000 || moment - now < -86400_000) (no(m[0], 'There is no such day in the next 12 months.'), (moment = null))
    }
  } else if ((m = take(`\\b(?:(?:on\\s+)?the|on|every|each)\\s+${DATES.replace('(?:st|nd|rd|th)?', '(?:st|nd|rd|th)')}(?:\\s+(?:day\\s+)?(?:of|in)\\s+(?:the|every|each)\\s+month)?(?=\\W|\\u0001|$)`)) || (calendar === 'month' && (m = take(`\\bon\\s+(?:day\\s+)?${DATES}`)))) {
    dates = [...new Set(m[1].match(/\d+/g).map(Number))]
    if (!calendar && !/every|each|month/i.test(m[0]) && dates.length < 2) assumed.push('This is each month. For a single day write the month too, like “on 5 January”.')
    calendar = true
  }
  // "tomorrow", "in 2 hours"
  if (!calendar && !every && !moment) {
    if ((m = take(`\\bin\\s+(half an hour|${NUMBER}\\s*(?:m|mins?|minutes?|h|hrs?|hours?|days?|weeks?))\\b(?!\\s+(?:the|a|each)\\b)`))) {
      const [, n, unit] = m[1].match(/(\S+?)\s*(m|h|d|w)[a-z]*$/i) || [, 'half', 'h']
      moment = new Date(now.getTime() + (/half/i.test(m[1]) ? 1800 : count(n) * SECONDS[unit.toLowerCase()]) * 1000 + 59_999)
      if (/[mh]/i.test(unit)) moment.exact = true
    } else if ((m = take('\\b(today|tonight|tomorrow)\\b(?![’\']s)'))) {
      // "look at today" says what to look at, and not when.
      const alone = /tonight|tomorrow/i.test(m[1]) || re(`${AT}|${SURE}\\s*\\u0001`).test(rest)
      if (!alone) rest = rest.replace('\u0001', m[1])
      else {
        moment = new Date(now.getFullYear(), now.getMonth(), now.getDate() + /tomorrow/i.test(m[1]))
        night = /tonight/i.test(m[1])
      }
    } else if ((m = take(`\\b(?:this|in\\s+the)\\s+(morning|afternoon|evening)\\b`))) {
      onePart = m[1].toLowerCase()
      moment = new Date(now.getFullYear(), now.getMonth(), now.getDate())
      assumed.push(`Only this once. Write “every ${onePart}” for each day.`)
    }
  }

  // The hours of it.
  let from = null
  const known = every || calendar || moment
  if (known && !moment && (m = take(`\\b(?:(?:between|from)\\s+)(${CLOCK})\\s*(?:and|to|until|till|-|–)\\s*(${CLOCK})`))) {
    from = [time(m[1]), time(m[2])]
    if (from[1]?.bare && from[0] && from[1].h <= from[0].h && from[1].h < 12) from[1].h += 12
    if (!from[0] || !from[1] || from[1].h <= from[0].h) (no(m[0], 'Give two times of the same day, like “from 9 to 17”.'), (from = null))
  }
  const begins = every && every < 86400 && !from ? take(`\\b(?:starting|beginning|from)\\s+(?:at\\s+|from\\s+)?(${CLOCK})`) : null
  let times = []
  const beside = known ? take(`(?:\\u0001\\s*,?\\s*)${PART}(?=\\W|\\u0001|$)`) : null
  // Beside the other time words any number is an hour. Further off it has to look like one, or stand at an end.
  const at = known ? take(`\\u0001[\\s,]*(?:${AT})`) || take(`^\\s*(?:${AT})`) || take(`\\b(?:${AT})(?=\\s*\\u0001)`) || take(`(?:^|\\s)(?:${AT})(?=\\s*(?:$|[,.;!?)]|and\\b|then\\b|\\u0001))`) || take(`(?:^|\\s)(?:at|@)\\s+((?:[01]?\\d|2[0-4])(?:[:.h][0-5]\\d(?:\\s*[ap]\\.?m\\b)?|\\s*[ap]\\.?m\\b)|noon|midnight|midday)`) || take(`\\u0001\\s*,?\\s*(${SURE})`) || take(`(${SURE})(?=\\s*,?\\s*(?:on\\s+)?\\u0001)`) || (days || calendar ? take(`\\u0001\\s*,?\\s*(${CLOCK})(?=\\s*(?:$|[,.;:!?)a-z]))${ENDS}`) : null) : every ? null : take(`^\\s*(?:${AT})`) || take(`\\b(?:at|@|by|around)\\s+(${SURE})`)
  if (at) {
    for (const part of (at[1] || at[0]).split(re(`${AND}(?:at\\s+)?`)).filter(Boolean)) {
      const t = time(part)
      t ? times.push(t) : no(part, 'There is no such time.')
    }
  }
  const part = beside || (known || times.length ? take(`(?:\\u0001\\s*,?\\s*|\\s)${PART}(?=\\W|\\u0001|$)`) : null)
  if (part || night || onePart) {
    const word = part?.[1].toLowerCase() || onePart || 'night'
    if (!times.length) {
      times = [{ h: PARTS[word][0], m: 0 }]
      assumed.push(`“${big(word)}” is taken as ${clock(...PARTS[word])}.`)
    } else for (const t of times) if (t.bare && t.h < 12 && !/morning/.test(word) && !(word === 'night' && t.h < 5)) (t.h += 12), (t.bare = false)
    if (word === 'morning') times.forEach(t => (t.bare = false))
  }
  for (const t of times) if (t.bare && t.h > 0 && t.h < 7) assumed.push(`${t.h} is taken as ${clock(t.h, t.m)}, in the night. Write “${t.h} pm” for the afternoon.`)

  // ---- put together
  const out = { schedule: null, start: null, once: false, assumed, unclear }
  const usual = () => {
    if (times.length) return
    times = [{ h: 9, m: 0 }]
    assumed.push(`You gave no time, so it’s ${clock(9, 0)}.`)
  }
  const cron = (minute, hour) => `${minute} ${hour} ${dates?.join() || '*'} ${Array.isArray(months) ? months.join() : '*'} ${days ? [...days].sort().join() : '*'}`
  if (moment) {
    if (!moment.exact) {
      usual()
      moment.setHours(times[0].h, times[0].m, 0, 0)
    }
    if (times.length > 1) no(at[0], 'A single run has one time.')
    if (moment <= now) {
      if (onePart) moment.setDate(moment.getDate() + 1)
      else if (assumed.some(a => a.startsWith('Only this once'))) moment.setDate(moment.getDate() + 7)
      else no(clock(moment.getHours(), moment.getMinutes()), 'That time has passed.')
    }
    Object.assign(out, { once: true, schedule: `${moment.getMinutes()} ${moment.getHours()} ${moment.getDate()} ${moment.getMonth() + 1} *` })
  } else if (every >= 86400) {
    const n = every / 86400
    if (n % 7 && days) no(`every ${n} days`, 'Choose days, or a number of days.')
    if (times.length > 1) no(at[0], 'With this rhythm there is one time a day.')
    if (n === 1 || (n === 7 && days)) {
      usual()
      out.schedule = named(days, times[0])
    } else {
      if (times.length || days) usual()
      if (times.length) {
        const start = new Date(now.getFullYear(), now.getMonth(), now.getDate(), times[0].h, times[0].m)
        while (start <= now || (days && !days.includes(start.getDay()))) start.setDate(start.getDate() + 1)
        out.start = start / 1000
        if (n % 7 === 0 && !days) assumed.push(`You gave no day, so it starts on ${big(DAYS[start.getDay()])}.`)
      } else assumed.push('Counted from the moment you turn it on.')
      out.schedule = n % 7 ? `every ${n} days` : `every ${n / 7} weeks`
    }
  } else if (every) {
    const [unit, size] = every % 3600 ? (every % 60 ? ['second', 1] : ['minute', 60]) : ['hour', 3600]
    const n = every / size
    if (begins && time(begins[1]) && unit === 'hour' && 24 % n === 0 && !days && !dates) {
      const { h, m } = time(begins[1])
      out.schedule = cron(m, Array.from({ length: 24 / n }, (_, i) => (h + i * n) % 24).sort((a, b) => a - b).join())
    } else if (begins) no(begins[0], 'It counts from the moment you turn it on. Give both ends, like “from 9 to 17”.')
    else if (!days && !dates && !from && !times.length) out.schedule = n === 1 ? `every ${unit}` : `every ${n} ${unit}s`
    else if (times.length) no(at?.[0] || part[0], `It can’t run ${n === 1 ? `every ${unit}` : `every ${n} ${unit}s`} and at a set time.`)
    else if (unit === 'second' || (unit === 'minute' ? 60 : 24) % n) no(`every ${n} ${unit}s`, 'Within hours or days it has to fit evenly into the hour, like every 15 or 30 minutes.')
    else {
      const last = from && (unit === 'hour' || from[1].m ? from[1].h : from[1].h - 1)
      const hours = from ? `${from[0].h}-${last}` : '*'
      if (from && (from[0].m || (from[1].m && unit === 'minute'))) assumed.push('Counted in whole hours.')
      out.schedule = unit === 'hour' ? cron(from?.[0].m || 0, n === 1 ? hours : `${hours}/${n}`) : cron(`*/${n}`, hours)
    }
  } else if (calendar) {
    if (from) {
      times = [from[0]]
      assumed.push(`It starts at ${clock(from[0].h, from[0].m)}.`)
    }
    usual()
    if (calendar === 'week' && !days) {
      days = [1]
      assumed.push('You gave no day, so it’s Monday.')
    }
    if (calendar === 'month' && !dates) {
      if (days) no(days.map(d => big(DAYS[d])).join(), 'It can’t count weekdays in a month. Use a date, like “on the 1st”.')
      dates = [1]
      assumed.push('You gave no day, so it’s the 1st.')
    }
    if (months === 'year') no('every year', 'Say on which day, like “every year on 5 January”.')
    if (dates && days) no(days.map(d => big(DAYS[d])).join(), 'Choose dates or days of the week, not both.')
    if (dates?.some(d => d < 1 || d > 31)) no(`the ${dates.join()}`, 'There is no such date.')
    else if (dates?.some(d => d > 28) && !Array.isArray(months)) assumed.push(`Months without a ${Math.max(...dates)}th are left out.`.replace('31th', '31st'))
    if (new Set(times.map(t => t.m)).size > 1) no(at[0], 'Two times have to be at the same minute of the hour, like 8:30 and 17:30.')
    out.schedule = times.length > 1 || months ? cron(times[0].m, times.map(t => t.h).sort((a, b) => a - b).join()) : dates ? `on the ${dates.map(nth).join(' and ')} at ${stamp(times[0])}` : named(days, times[0])
  } else if (times.length) {
    if (times.length > 1) no(at[0], 'Say on which days, like “every day at 8 and 17”.')
    const next = new Date(now.getFullYear(), now.getMonth(), now.getDate(), times[0].h, times[0].m)
    if (next <= now) next.setDate(next.getDate() + 1)
    assumed.push(`You gave no day, so it’s once, ${next.getDate() === now.getDate() ? 'today' : 'tomorrow'}. Write “every day” for each day.`)
    Object.assign(out, { once: true, schedule: `${next.getMinutes()} ${next.getHours()} ${next.getDate()} ${next.getMonth() + 1} *` })
  }
  if (unclear.length) out.schedule = null
  // Time words that nothing above took. The word "every" alone isn't one: "every page".
  const left = rest.match(re(`\\b(?:every|each)\\s+(?:\\u0001|other\\b|\\d+\\S*(?:\\s+\\w+)?|(?:few|couple|several)\\s+\\w+|(?:second|minute|hour|day|week|month|year|quarter|season|decade|spring|summer|autumn|fall|winter|full moon|${DAY}|${SET}|school|night)\\b|(?:${Object.keys(PARTS).join('|')})\\b|(?:${MONTH})\\b)`)) || (known && rest.match(re(`\\b(?:and|or)\\s+(?:on\\s+)?(?:${DAY}|${SET})(?=\\W|$)|\\b(?:(?:daily|weekly|monthly|hourly)(?=\\s*(?:$|[,.;])))`)))
  if (left && !unclear.length) (no(left[0], 'I don’t know this one. Write it like “every weekday at 8”, “every 2 hours” or “on the 1st at 9”.'), (out.schedule = null))
  out.rest = rest
  return out
}
const stamp = t => `${t.h}:${two(t.m)}`
const nth = d => d + (d % 10 === 1 && d !== 11 ? 'st' : d % 10 === 2 && d !== 12 ? 'nd' : d % 10 === 3 && d !== 13 ? 'rd' : 'th')
function named(days, t) {
  const all = days ? [...days].sort().join() : ''
  const which = !days || all === '0,1,2,3,4,5,6' ? 'day' : all === '1,2,3,4,5' ? 'weekday' : all === '0,6' ? 'weekend' : days.map(d => DAYS[d]).join(',')
  return `every ${which} at ${stamp(t)}`
}

const daily = days => (days.length > 4 && days.length < 7 ? `day except ${list(DAYS.filter((_, d) => !days.includes(d)).map(big))}` : list(days.map(d => big(DAYS[d]))))
/** A schedule as the daemon keeps it, in words he reads. */
export function words(schedule) {
  if (!schedule) return ''
  const s = schedule.trim().toLowerCase()
  const fields = s.split(/\s+/)
  const plain = s.match(/^(.*) at (\d{1,2})(?::(\d\d))?$/)
  if (plain) {
    const named = plain[1].replace(/^every /, '').split(',').map(d => DAYS.indexOf(d.trim()))
    const which = named.every(d => d >= 0) ? `Every ${daily(named)}` : big(plain[1].replace(/,/g, ', ').replace(/, ([^,]*)$/, ' and $1'))
    return `${which} at ${clock(+plain[2], +(plain[3] || 0))}`
  }
  if (fields.length !== 5 || !/^[\d*]/.test(s)) return big(s)
  const [minute, hour, date, month, week] = fields
  const numbers = f => f.split(',').flatMap(p => (([a, b]) => Array.from({ length: (b ?? a) - a + 1 }, (_, i) => a + i))(p.split('-').map(Number)))
  const days = week === '*' ? '' : ({ '1,2,3,4,5': 'weekday', '0,6': 'weekend' })[numbers(week).map(d => d % 7).sort().join()] || daily(numbers(week).map(d => d % 7))
  const within = h => (h === '*' ? '' : ` from ${clock(+h.split('-')[0], 0)} to ${clock(+(h.split('-')[1] ?? h), minute.startsWith('*/') ? 59 : +minute || 0)}`)
  const on = date !== '*' && month !== '*' ? ` on ${list(numbers(date))} ${list(numbers(month).map(m => big(MONTHS[m - 1])))}` : date !== '*' ? ` on the ${list(numbers(date).map(nth))}` : days ? ` every ${days}` : ' every day'
  let m
  if (/[^\d,*/-]/.test(minute + hour + date + month) || [date, month].some(f => /\/|\*./.test(f))) return `By the calendar: ${s}`
  if ((m = minute.match(/^\*\/(\d+)$/)) && /^(\*|\d+(-\d+)?)$/.test(hour)) return `Every ${m[1]} minutes${within(hour)}${on === ' every day' ? '' : on.replace(' every ', ', ')}`.replace(', weekday', ' on weekdays').replace(', weekend', ' at weekends')
  if (/^\d+$/.test(minute) && (m = hour.match(/^(\*|\d+-\d+)(?:\/(\d+))?$/))) return `Every ${m[2] ? `${m[2]} hours` : 'hour'}${within(m[1])}${on === ' every day' ? '' : on.replace(' every ', ', ')}`.replace(', weekday', ' on weekdays').replace(', weekend', ' at weekends')
  if (/^\d+$/.test(minute) && /^[\d,-]+$/.test(hour)) return big(`${on.trim()} at ${list(numbers(hour).map(h => clock(h, +minute)))}`)
  return `By the calendar: ${s}`
}

// ---- the whole sentence
const URL = '(?<![\\w@./-])(?:https?://[^\\s,;)>"”]+|(?:localhost|\\d+\\.\\d+\\.\\d+\\.\\d+)(?::\\d+)?(?:/[^\\s,;)]*)?|(?:[a-z0-9-]+\\.)+(?:com|org|net|io|dev|ai|app|co|de|eu|uk|fr|nl|ch|at|es|it|se|no|fi|dk|pl|us|ca|info|gov|edu|example|test|local|xyz|sh|me|tv|cloud|so|page|site|blog|news|shop|store|tech)\\b(?::\\d+)?(?:/[^\\s,;)]*)?)'
const FOLDER = '(?:~|/)[^\\s,;:]*|(?:my|the)?\\s*(?:downloads?|desktop|documents|pictures|screenshots?)(?:\\s+folder)?\\b'
const TYPES = { pdf: '*.pdf', image: '*.png, *.jpg, *.jpeg, *.webp', picture: '*.png, *.jpg, *.jpeg, *.webp', photo: '*.jpg, *.jpeg, *.png, *.heic', screenshot: '*.png', csv: '*.csv', spreadsheet: '*.xlsx', zip: '*.zip', markdown: '*.md', text: '*.txt', video: '*.mp4' }
const IF = '(?:when(?:ever)?|if|once|as soon as|the (?:moment|minute|second)|every time|each time|any time)'
const CHANGES = '(?:changes?|changed|updates?|is updated|has been updated|is different|differs|something new|anything new|what[’\']?s new|goes (?:up|down)|drops?|rises?)'

/** A sentence → { kind, schedule, start, once, trigger, does, name, subject, assumed, unclear, missing }. `tasks` and `projects` are his: [{ id, title }]. */
export function read(text, { now = new Date(), tasks = [], projects = [], task = null } = {}) {
  let left = text.replace(/\s+/g, ' ').trim()
  const cut = pattern => {
    const m = left.match(re(pattern))
    if (m) left = `${left.slice(0, m.index)} ${left.slice(m.index + m[0].length)}`
    return m
  }
  const out = { kind: 'time', schedule: null, start: null, once: false, trigger: {}, does: '', name: '', subject: '', assumed: [], unclear: [], missing: [] }
  let m

  // A place on this computer, with something about it that is to be noticed.
  const local = left.match(/(?:^|\s)((?:~|\/)[\w.@~/-]*\w\/?)/)
  const notices = re(`\\b(?:${IF}|watch|monitor|keep an eye on|for (?:new|changes)|new \\w+ in)\\b`)
  const file = `(?:an?|any|the|new|another|every|each|some)?\\s*(?:new\\s+)?([\\w.*-]+(?:\\s+[\\w-]+)?)\\s+(?:appears?|lands?|arrives?|shows? up|comes? in|is (?:added|saved|put|dropped|downloaded|there)|gets? (?:added|saved|downloaded))`
  const path = '((?:~|/)[^\\s,;:]*/)([^\\s,;:/]+\\.\\w+)'
  const place = `(?:\\s+(?:in(?:to|side)?|on|to|at)\\s+(${FOLDER}))`
  const done = '(?:(?:is|gets|has|was)\\s+)?(?:done|finish(?:es|ed)|ends|ended|complete[sd]?|ready|fails?|failed)'
  if ((m = cut(`\\b${IF}\\s+(?:there(?:[’']s| is)\\s+)?${file}${place}`) || cut(`\\b(?:for\\s+)?(?:every|each|any)\\s+(?:new\\s+)([\\w.*-]+(?:\\s+files?)?)${place}`) || (m = left.match(re(`\\bwatch\\s+(${FOLDER})\\s+for\\s+(?:new\\s+)?([\\w.*-]+)(?:\\s+files?)?`))) && ((left = left.replace(m[0], ' ')), (m = [m[0], m[2], m[1]])) || cut(`\\bwatch\\s+(?:the\\s+)?(?:folder\\s+)?(?:for\\s+(?:new\\s+)?([\\w.*-]+)(?:\\s+files?)?\\s+in\\s+)?((?:~|/)[^\\s,;:]*|my downloads(?:\\s+folder)?)`))) {
    out.kind = 'file'
    out.trigger = { folder: folder(m[2]), glob: glob(m[1]) }
  } else if ((m = cut(`\\b(?:${IF}|watch|monitor)\\s+(?:the\\s+file\\s+)?${path}(?:\\s+(?:is|gets?|has)?\\s*(?:changes?|changed|updated|updates|bigger|smaller|longer|written|modified|grows))?`))) {
    out.kind = 'file'
    out.trigger = { folder: m[1].replace(/(.)\/$/, '$1'), glob: m[2].replace(/[.!?]+$/, '') }
  } else if (local && notices.test(left)) {
    const [, folder, name] = local[1].match(/^(.*?)\/([^/]+\.\w{1,5})$/) || [, local[1].replace(/(.)\/$/, '$1'), '']
    const type = left.match(re(`\\b(${Object.keys(TYPES).join('|')})s?\\b`))?.[1]
    out.kind = 'file'
    out.trigger = { folder: folder || '/', glob: name || (type ? TYPES[type.toLowerCase()] : '*') }
    cut(`^(?:please\\s+)?(?:watch|monitor|keep an eye on)\\b.*?${local[1].replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?:\\s+for\\s+(?:new\\s+)?[\\w.*-]+(?:\\s+files?)?)?`)
  } else if ((m = cut(`\\b(?:${IF}|after)\\s+(?:(this|the) task|(?:the\\s+)?task\\s+[“"']?(.+?)[”"']?|(?:any|every|each|a|all)\\s+tasks?(?:\\s+in\\s+(?:the\\s+)?(?:project\\s+)?[“"']?([^,”"']+?)[”"']?)?)\\s*(?:${done})(?=\\W|$)`)) || (m = cut(`\\bafter\\s+(?:(this|the) task|(?:the\\s+)?task\\s+[“"']?([^,”"']+)[”"']?|(?:every|each|any|all)\\s+tasks?(?:\\s+in\\s+(?:the\\s+)?(?:project\\s+)?[“"']?([^,”"']+?)[”"']?)?)(?=,|$|\\s+(?:then\\s+)?(?:write|send|make|tell|check|look|run|summari[sz]e)\\b)`)) || (m = known(`\\b(?:${IF}|after)\\s+(?:the\\s+)?[“"']?TITLE[”"']?\\s*(?:task\\s+)?(?:${done})?(?=\\W|$)`))) {
    out.kind = 'task'
    const fails = /fail/i.test(m[0])
    if (fails) out.trigger.states = ['failed']
    if (m.id || m[2]) {
      const id = m.id || find(tasks, m[2])
      if (id) out.trigger.task = id
      else (out.missing.push('task'), (out.subject = m[2]))
    } else if (m[1]) task ? (out.trigger.task = task) : out.missing.push('task')
    else if (m[3]) {
      const id = find(projects, m[3].replace(/\s+project$/i, ''))
      if (id) out.trigger.project = id
      else out.unclear.push({ words: m[3], why: 'There is no project with this name.' })
    }
    if (out.trigger.task && !/every|each|whenever/i.test(m[0])) out.trigger.once = true
  }
  function known(pattern) {
    for (const t of [...tasks].sort((a, b) => b.title.length - a.title.length)) {
      if (t.title.length < 3) continue
      const m = cut(pattern.replace('TITLE', () => t.title.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))
      if (m) return Object.assign(m, { id: t.id })
    }
  }

  const url = left.match(re(URL))
  const t = when(url ? left.replace(url[0], '\u0002') : left, now)
  if (out.kind === 'time') {
    const body = t.rest.replace(/\u0002/g, url?.[0] || '')
    const event = body.match(re(`\\b${IF}\\s+(?!(?:anything|something|it|there|any|you|i|we|they|nothing)\\b)([^,]*?)\\s+(?:${CHANGES}|says?|shows?|has|contains?|mentions?|no longer|is\\b)`))
    const watches = /\b(watch|monitor|keep an eye on|track)\b/i.test(body)
    const changes = re(`\\b${CHANGES}\\b`).test(body)
    const page = url || /\b(page|site|website|web ?page|blog|feed|changelog|listing|url|this tab)\b/i.test(body)
    const opens = url && !t.schedule && re(`\\b${IF}\\b`).test(body)
    const waits = !page && !t.schedule && !t.unclear.length && body.match(re(`\\b(?:${IF}|after)\\s+(?:the\\s+|my\\s+)?([^,]+?)\\s+${done}(?=\\W|$)`))
    if (waits) {
      out.kind = 'task'
      out.subject = waits[1]
      out.missing.push('task')
      if (/fail/i.test(waits[0])) out.trigger.states = ['failed']
      t.rest = body.replace(waits[0], ' ')
    } else if (page && (changes || watches || opens || (event && url))) {
      out.kind = 'page'
      if (url) out.trigger.url = web(url[0])
      else {
        out.subject = subject(body)
        out.missing.push('url')
      }
    } else if (!page && !t.schedule && !t.unclear.length && (watches || event)) {
      out.unclear.push({ words: tidy(event?.[0] || body.match(/\b(watch|monitor|keep an eye on|track)\b.*/i)[0]).slice(0, 60), why: 'It can watch a web page, a folder or a task. Say which one, with its address or name.' })
    }
  }
  out.assumed.push(...t.assumed)
  out.unclear.push(...t.unclear)
  if (out.kind === 'page' || out.kind === 'time') Object.assign(out, { schedule: t.schedule, start: t.start })
  else if (out.kind === 'file' && interval(t.schedule)) out.assumed.push('It starts as soon as a file comes, so it needs no times.')
  else if (t.schedule || t.unclear.length) out.unclear.push({ words: text.trim().slice(0, 60), why: `It starts ${out.kind === 'file' ? 'when a file arrives' : 'after a task'} or at a time, not both.` })
  out.once = t.once
  if (t.once && out.schedule) out.trigger.once = true
  if (out.kind === 'page' && !out.schedule && !out.unclear.length) {
    out.schedule = 'every 15 minutes'
    out.assumed.push('You didn’t say how often, so it looks every 15 minutes.')
  }
  if (out.kind === 'time' && !out.schedule && !out.unclear.length) out.missing.push('when')

  let does = tidy((out.kind === 'file' || out.kind === 'task' ? left : t.rest).replace(/\u0002/g, url?.[0] || ''))
  // "when example.com changes, tell me": what starts it isn't part of the work.
  if (out.kind === 'page') does = tidy(does.replace(re(`^${IF}\\s+[^,]*?\\b(?:${CHANGES})(?:\\s*,|\\s+then\\b|\\s+(?=tell|send|write|let|make|notify|summari[sz]e))`), ''))
  if (out.kind === 'page' && (!does || re(`^(?:watch|monitor|track|keep an eye on|check|look at)?\\s*(?:${URL})?\\s*(?:for changes)?$`).test(does))) does = 'Tell me what changed.'
  if (out.kind === 'file' && !does) out.missing.push('does')
  if (out.kind !== 'page' && !does && !out.missing.includes('does')) out.missing.push('does')
  if (out.unclear.length) out.assumed = []
  out.does = does ? big(does) : ''
  out.name = title(out, tasks)
  if (out.kind === 'time' && out.schedule) {
    // A scheduled read is not a change trigger. Keep the address in a field of its own.
    if (url) {
      out.trigger.url = web(url[0])
      out.does = out.does.replace(re(URL), 'this page')
    } else if (/\b(here|this (?:page|tab|site|website))\b/i.test(does)) {
      out.subject = 'this'
      out.missing.push('url')
    } else if (/\b(page|website|site|tickets?|inbox|requests|issues|orders|dashboard|ticket queue)\b/i.test(does)) {
      out.missing.push('url')
    }
  }
  return out
}
const tidy = s => s.replace(/[\u0001\u0002]/g, ' ').replace(/\s+/g, ' ').replace(/\s+([,.;:!?])/g, '$1').replace(/([,;:])(?:\s*[,;:])+/g, '$1').replace(/^(?:[\s,;:.–-]+|(?:and|then|please|also|could you|can you|i want you to|i[’']d like you to)\b[\s,]*)+/i, '').replace(/(?:[\s,;:–-]+|\b(?:and|then|on|at))+$/i, '').trim()
export const web = u => (/^https?:/i.test(u) ? u : /^(localhost|\d+\.\d+\.\d+\.\d+)/.test(u) ? `http://${u}` : `https://${u}`).replace(/[.!?]+$/, '')
function folder(text) {
  const t = text.trim()
  if (/^[~/]/.test(t)) return t.replace(/[.!?]+$/, '')
  const name = t.toLowerCase().match(/download|desktop|document|picture|screenshot/)[0]
  return { download: '~/Downloads', desktop: '~/Desktop', document: '~/Documents', picture: '~/Pictures', screenshot: '~/Pictures' }[name]
}
/** "PDF", "*.csv", "invoice" → patterns as the daemon takes them. */
function glob(what = '') {
  const w = what.toLowerCase().replace(/^(new|a|an)\s+/, '').replace(/\s*\bfiles?$/, '')
  if (/[*?]/.test(w)) return w
  if (/^\.\w+$/.test(w)) return `*${w}`
  if (/\.\w+$/.test(w)) return w
  const type = Object.keys(TYPES).find(t => w.replace(/s$/, '').split(' ').at(-1) === t)
  return type ? TYPES[type] : !w || /^(file|something|anything|it|document|download|one)s?$/.test(w) ? '*' : `*${w.split(' ')[0]}*`
}
const find = (all, name) => {
  const n = name.trim().toLowerCase()
  const fits = all.filter(t => t.title.toLowerCase() === n)
  const near = fits.length ? fits : all.filter(t => t.title.toLowerCase().includes(n))
  return near.length === 1 ? near[0].id : null
}
/** What he calls the page: "the status page" → "status". */
function subject(text) {
  if (/\bthis (?:page|tab|site)\b/i.test(text)) return 'this'
  const m = text.match(/\b((?:[\w’'-]+\s+){0,3}?(?:page|site|website|web ?page|blog|feed|changelog|listing))\b/i)
  return (m?.[1] || '').replace(/\b(?:page|site|website|web ?page)$/i, '').trim().split(/\s+/).filter(w => !/^(look|at|check|watch|open|read|visit|monitor|keep|an|a|eye|on|the|my|our|if|when|whether|web|see|for|of|and|go|to|track|this|that)$/i.test(w)).join(' ')
}
function title({ kind, trigger, does, subject }, tasks) {
  if (kind === 'page') {
    if (trigger.url) return (globalThis.URL.parse(trigger.url)?.host || 'Page').replace(/^www\./, '')
    return subject && subject !== 'this' ? big(/blog|feed|changelog|listing/i.test(subject) ? subject : `${subject} page`) : 'Watch a page'
  }
  if (kind === 'task' && !does) return big(`after ${tasks.find(t => t.id === trigger.task)?.title || 'a task'}`)
  const words = does.replace(re(URL), u => globalThis.URL.parse(web(u))?.host || u).replace(/^(?:tell me|give me|let me know|send me|write me)\s+(?:about\s+)?/i, '').split(/[.,;:!?](?=\s|$)|\s(?:and|then)\s/)[0].split(' ')
  return big(words.slice(0, 7).join(' ')).slice(0, 60)
}
/** The words for a schedule when they can be read back, and otherwise the schedule as it is: for a field he can change. */
export function editable(schedule) {
  const said = words(schedule)
  const again = when(said)
  return again.schedule && !again.unclear.length && words(again.schedule) === said ? said : schedule
}
/** The seconds between two runs of a schedule that only counts, or 0. */
export function interval(schedule) {
  const m = schedule?.trim().toLowerCase().match(/^every (?:(\d+) ?(s|m|h|d|w)[a-z]*|(second|minute|hour))$/)
  return m ? (+m[1] || 1) * SECONDS[(m[2] || m[3])[0]] : 0
}
