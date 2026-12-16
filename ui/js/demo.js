/* ---------- Demo library (fictional, silent). The host replaces it with a "library" message. ---------- */
export const DEMO = (() => {
 const artists = [
  ['ar.north-hall', 'North Hall', ['#34404D', '#D9DDE2', '#1C232B'], {sky: '#3B4756', sun: '#D6DADF', hill: '#1C222A'}],
  ['ar.mira-vale', 'Mira Vale', ['#8E2F22', '#F5D3A8', '#4A140E']],
  ['ar.june-motel', 'June Motel', ['#B47A9B', '#FBE3EF', '#4C2340']],
  ['ar.oren-grey', 'Oren Grey', ['#C4B49A', '#F1E7D6', '#4B4033']],
  ['ar.lina-sol', 'Lina Sol', ['#8C1C24', '#EFA79F', '#3E0B10']],
  ['ar.elio-park', 'Elio Park', ['#1E3A66', '#8EC3F0', '#0D1B33']],
  ['ar.mae-ellis', 'Mae Ellis', ['#2C4A60', '#C7D6E2', '#142330']]
 ].map(([id, name, avatar, banner]) => ({id, name, avatar, banner: banner || null}));
 const albums = [
  ['al.shoreline', 'Shoreline', 'ar.north-hall', '2019-04-12', 'Indie', '2026-12-10', ['bands', '#D9D4C7', '#8FA3B5', '#E4DFD3', '#2F3A46'], [['c001', 'Low Tide', 222], ['d101', 'Salt Lines', 201], ['c007', 'Harbor', 188], ['d102', 'Breakwater', 236], ['d103', 'Gulls at Noon', 174], ['d104', 'Paper Boats', 249], ['d105', 'The Long Pier', 263]]],
  ['al.live-at-dusk', 'Live at Dusk', 'ar.north-hall', '2022-10-07', 'Indie', '2026-12-14', ['orb', '#272B33', '#111318', '#DADCE0'], [['c003', 'Harbor (Live)', 312], ['d111', 'Breakwater (Live)', 251], ['d112', 'Low Tide (Live)', 240], ['d113', 'Lanterns', 284]]],
  ['al.afterglow', 'Afterglow', 'ar.mira-vale', '2021-06-18', 'R&B', '2026-12-02', ['orb', '#C9573F', '#7A1F16', '#F6D5AE'], [['c002', 'Blue Hour', 247], ['d121', 'Slow Burn', 213], ['d122', 'Satin', 198], ['d123', 'Late Bloom', 231], ['d124', 'Ember', 205]]],
  ['al.daydreams', 'Daydreams', 'ar.june-motel', '2018-08-17', 'Dream pop', '2026-12-12', ['sunset', '#E7AACA', '#FBEFC9', '#5F3B7B'], [['c004', 'Soft Focus', 195], ['d131', 'Polaroid', 182], ['d132', 'Pool Lights', 226], ['d133', 'Sleepwalk', 240]]],
  ['al.distance', 'Distance', 'ar.oren-grey', '2020-02-28', 'Folk', '2026-11-20', ['slope', '#C6A27E', '#5B3E2F', '#F2E7D3'], [['c005', 'Northbound', 282], ['d141', 'Mile Markers', 219], ['d142', 'Two Rivers', 255]]],
  ['al.bloom', 'Bloom', 'ar.lina-sol', '2023-05-05', 'Soul', '2026-12-08', ['sunset', '#B3262E', '#F0ADA3', '#4A0F15'], [['c006', 'Velvet Sky', 239], ['d151', 'Honey Light', 207], ['d152', 'Petals', 188], ['d153', 'Open Window', 221]]],
  ['al.satellites', 'Satellites', 'ar.elio-park', '2017-09-22', 'Electronic', '2026-12-15', ['arch', '#1D3A6A', '#8EC5F2', '#0D1A33'], [['c008', 'In Orbit', 242], ['d161', 'Telemetry', 266], ['d162', 'Low Earth', 230], ['d163', 'Signal', 199]]],
  ['al.morning-air', 'Morning Air', 'ar.mae-ellis', '2024-03-15', 'Folk pop', '2026-12-05', ['slope', '#9DB6C9', '#2E4A62', '#F2F2EF'], [['c009', 'First Light', 203], ['d171', 'Kettle Song', 176], ['d172', 'Dew', 194]]]
 ];
 const songs = [], albumList = [];
 for (const [id, title, artist, released, genre, added, cover, tracks] of albums) {
  const ids = tracks.map(([sid, t, sec]) => { songs.push({id: sid, title: t, artistId: artist, albumId: id, durationMs: sec * 1000, identity: {catalog: sid}}); return sid; });
  albumList.push({id, title, artistId: artist, released, genre, added, cover, songIds: ids});
 }
 const playlists = [
  {id: 'pl.golden-hour', title: 'Golden Hour', cover: ['sunset', '#E8875A', '#FEDD8A', '#3E2D55'], songIds: ['c001', 'c002', 'c003', 'c004', 'c005', 'c006', 'c007', 'c008', 'c009']},
  {id: 'pl.night-drive', title: 'Night Drive', cover: ['orb', '#251E42', '#130F24', '#F0A28C'], songIds: ['c008', 'c005', 'c002', 'c003']},
  {id: 'pl.sunday-slow', title: 'Sunday Slow', cover: ['bands', '#3A4452', '#C0392B', '#E9E3D6', '#1A1F26'], songIds: ['c004', 'c009', 'c006', 'c001']}
 ];
 const related = {};
 for (const a of artists) related[a.id] = artists.filter(b => b.id !== a.id).map(b => b.id);
 return {
  demo: true, artists, albums: albumList, songs, playlists, related,
  seed: {
   library: ['al.shoreline', 'al.afterglow', 'al.daydreams', 'al.bloom', 'al.satellites'].flatMap(a => albumList.find(x => x.id === a).songIds).concat(['c005', 'c009']),
   likes: ['c001', 'c002', 'c004', 'c006', 'c008', 'd122'],
   recent: ['c006', 'c007', 'c001', 'd131', 'c002', 'c008'],
   plays: {'ar.north-hall': 42, 'ar.mira-vale': 31, 'ar.lina-sol': 28, 'ar.june-motel': 22, 'ar.elio-park': 19, 'ar.mae-ellis': 12, 'ar.oren-grey': 9},
   plPlayed: {'pl.golden-hour': 3, 'pl.night-drive': 2, 'pl.sunday-slow': 1}
  }
 };
})();
