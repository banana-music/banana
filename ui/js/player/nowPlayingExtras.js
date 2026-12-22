import {sleepButtonLabel, sleepStatus} from '../sleepTimer.js';
import {scCredit} from '../soundcloud.js';
import {songInfo, openSongInfo} from '../songInfo.js';
import {album} from '../state.js';
import {esc} from '../ui/dom.js';
import {artistLinkHtml} from '../ui/links.js';
import {fsLyricsOpen, registerNowPlayingAction, registerNowPlayingSlot, toggleFsLyrics} from './fullscreen.js';
import {toggleSleepMenu} from './nowplaying.js';

/* ---------- What the full-screen view takes from Song info and the sleep timer ----------
   The full-screen view (fullscreen.js) knows nothing of either feature. They plug in through its two hooks, and this module is
   the only place that does it, so removing it leaves a working view with its plain built-in Credits card.
   - Credits card: replaces the built-in card with the real credits Song info holds. Artist, album, year, length and source always
     show when known; label, writers, producers and composers show only when the host supplied them (the dialog says "Not provided"
     for the rest; a card of blanks would only be noise). A link opens the full dialog with copy and share.
   - Lyrics button (top bar, first): shows only the line being sung (fullscreenLyrics.js), or the lyrics beside the cover when they
     have no times (lyrics.js), the same view as the panel's.
 - Song info button (top bar): opens the same dialog the panel's info button opens.
   - Sleep timer button (top bar): the clock, with the countdown or End of track in place of the icon while a timer runs, and the
     same menu as the panel's clock. It follows the panel's updates (nowplaying.js updateSleepButton). */

export function realCreditsHtml(s) {
 const m = songInfo(s.id, s);
 if (!m) return '';
 const al = s.albumId ? album(s.albumId) : null;
 const albumCell = m.album ? (al ? '<button class="textlink" data-act="go" data-route="album" data-id="' + esc(al.id) + '">' + esc(al.title) + '</button>' : esc(m.album)) : '';
 const link = m.link ? '<a class="textlink" href="' + esc(m.link.url) + '" target="_blank" rel="noopener noreferrer">' + esc(m.link.service) + '</a>' : '';
 const rows = [['Artist', artistLinkHtml(s)], ['Album', albumCell], ['Year', esc(m.year)], ['Length', esc(m.duration)], ['From', esc(m.source)],
  ['Label', esc(m.label)], ['Writers', esc(m.writers)], ['Producers', esc(m.producers)], ['Composers', esc(m.composers)], ['Link', link]].filter(r => r[1]);
 return '<dl class="fs-dl">' + rows.map(([k, v]) => '<div><dt>' + k + '</dt><dd>' + v + '</dd></div>').join('') + '</dl>' + (s.sc ? scCredit(s) : '') +
  '<button class="textlink fs-moreinfo" data-act="songInfo" data-id="' + esc(s.id) + '">Song info, copy and share</button>';
}

export function installNowPlayingExtras() {
 registerNowPlayingSlot('credits', {title: 'Credits', order: 10, render: realCreditsHtml});
 // Lyrics come first in the top bar.
 registerNowPlayingAction({id: 'lyrics', label: () => fsLyricsOpen() ? 'Hide lyrics' : 'Show lyrics', icon: 'lyrics', pressed: fsLyricsOpen, run: () => { toggleFsLyrics(); }});
 registerNowPlayingAction({id: 'songInfo', label: 'Song info and credits', icon: 'info', needsSong: true, run: s => { if (s) openSongInfo(s.id); }});
 registerNowPlayingAction({id: 'sleep', label: () => sleepButtonLabel(), icon: 'clock', menu: true, badge: () => sleepStatus().buttonText, run: (s, button) => toggleSleepMenu(button)});
}
