import { readFileSync } from 'node:fs';

// Tests that span several sheets need the same cascade as the app.
export const componentSheets = [
  'sidebar.css', 'controls.css', 'collections.css', 'tracks.css',
  'artist.css', 'home.css', 'playlists.css', 'apple-library.css',
];

export const componentStyles = componentSheets.map(name =>
  readFileSync(new URL('../../ui/styles/' + name, import.meta.url), 'utf8')
).join('\n');
