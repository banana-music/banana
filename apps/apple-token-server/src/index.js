// The Workers runtime accepts only handlers as exports from this file, so the code is in token.js.
import { handle } from './token.js';

export default {
  fetch: (request, env) => handle(request, env, Date.now()),
};
