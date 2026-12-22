/* ---------- The day of an add-on's song ----------
   The host sends one for a song when the add-on knew it: {day, uploaded}. `day` is YYYY-MM-DD, YYYY-MM or YYYY. `uploaded`
   is true when it is only the day the song was put on the service, which can be years after it came out. */
const DAY = /^\d{4}(-\d{2}){0,2}$/;
export const cleanDate = raw => raw && typeof raw === 'object' && typeof raw.day === 'string' && DAY.test(raw.day) ? {day: raw.day, uploaded: raw.uploaded === true} : null;
export const dateYear = date => date ? date.day.slice(0, 4) : '';

/* "1 May 2024", "May 2024" or "2024": only what the add-on named. */
export function dateLabel(date) {
 if (!date) return '';
 const [year, month, day] = date.day.split('-');
 if (!month) return year;
 const at = new Date(Date.UTC(+year, +month - 1, +(day || 1)));
 return at.toLocaleDateString('en-GB', {...(day ? {day: 'numeric'} : {}), month: 'short', year: 'numeric', timeZone: 'UTC'});
}

/* The heading of a column of these days. It says Released or Uploaded only when that is true of every one. */
export function dateHeading(dates) {
 const known = dates.filter(Boolean);
 return !known.length ? '' : known.every(d => d.uploaded) ? 'Uploaded' : known.some(d => d.uploaded) ? 'Date' : 'Released';
}
