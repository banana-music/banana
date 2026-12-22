/* Paces a search that follows the user's typing. The first text is sent at once. After that, at most one goes out per
   `interval`, and only when the one before it has answered (`settled`) or has taken longer than `slow`. The latest text
   is always the last one sent. */
export function pacer(run, {interval = 500, slow = 2000} = {}) {
 let pending = '', send = 0, cool = 0, wait = 0;
 const arm = () => {
  if (!pending || send || cool || wait) return;
  send = setTimeout(() => {
   send = 0;
   const text = pending;
   pending = '';
   cool = setTimeout(() => { cool = 0; arm(); }, interval);
   wait = setTimeout(() => { wait = 0; arm(); }, slow);
   run(text);
  }, 0);
 };
 const cancel = () => { pending = ''; clearTimeout(send); send = 0; };
 return {
  get pending() { return pending; },
  push(text) { pending = text; arm(); },
  settled() { clearTimeout(wait); wait = 0; arm(); },
  cancel,
  reset() { cancel(); clearTimeout(cool); clearTimeout(wait); cool = wait = 0; }
 };
}
