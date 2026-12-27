# Workbook frame

A page another app shows in an `<iframe>` to have a live, editable workbook in it. The page around
it opens a workbook in the frame, runs Office.js on it, and asks for its bytes to save, all with
`postMessage` (`protocol.ts`). The frame saves nothing itself.

Build it with `MOG_PAGE=frame npx vite build --config dev/app/vite.preview.config.ts`, after
`bash dev/engine-v1/build.sh`. It works in a frame sandboxed to `allow-scripts`, whose content
policy must allow `'unsafe-eval'` for scripts and the frame's own files, sent with
`Access-Control-Allow-Origin`, since a sandboxed frame has no origin.

A script's writes are one edit and one undo step. A script that throws changes nothing.
