/* ---------- Ways to get music into Banana: what an empty or unconnected page says ----------
   A folder, Apple Music and the add-ons are a free choice, so no line names one as if Banana needed it. Plain text; the
   caller escapes it. `apple` and `addons` say what this PC can offer now, `installed` that an add-on is here already, and
   `computer` is the word for it, PC or Mac. */

export const CONNECT_LINES = {
 title: 'Connect your music',
 emptyTitle: 'Add your music',
 openAccounts: 'Open Accounts',
 noService: 'No music service is connected.'
};

/* The line of the Home block, or '' when there is no service to offer. */
export function connectLine({apple, addons}) {
 if (apple) return addons ? 'Connect Apple Music, or install an add-on for Spotify or SoundCloud.' : 'Connect Apple Music.';
 return addons ? 'Install an add-on for Spotify or SoundCloud.' : '';
}
/* The line of a Home with no music at all: a folder on this PC or a service, as one choice. */
export function emptyLine({apple, addons, installed, computer}) {
 const folder = 'Choose a folder on this ' + computer;
 if (installed) return folder + ', or connect a service.';
 if (apple) return folder + (addons ? ', connect Apple Music, or install an add-on for Spotify or SoundCloud.' : ', or connect Apple Music.');
 return folder + (addons ? ', or install an add-on for Spotify or SoundCloud.' : '.');
}
