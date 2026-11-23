// `npm run dev`: serves the dev page, which draws a clip's captions in a window with the browser module.
import { serve } from './serve.mjs';

const { port } = await serve(Number(process.env.PORT ?? 5173));
console.log(`Open http://127.0.0.1:${port}/  (Ctrl-C to stop)`);
