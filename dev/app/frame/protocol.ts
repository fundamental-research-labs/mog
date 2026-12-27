/**
 * What the page around the frame and the frame say to each other with `postMessage`.
 *
 * A request carries an `id`, and its answer carries the same one. Events have none.
 */
export type FrameRequest =
  | { type: 'open'; name: string; bytes: ArrayBuffer; theme: FrameTheme }
  /** Run Office.js on the open workbook, as one edit and one undo step. */
  | { type: 'run'; code: string }
  /** The workbook as it is now, as an .xlsx. */
  | { type: 'bytes' }
  | { type: 'show'; sheet?: string; range?: string }
  | { type: 'look' }
  | { type: 'theme'; theme: FrameTheme }
  | { type: 'focus' };

export type FrameTheme = 'light' | 'dark';

export type FrameLook = { sheets: string[]; sheet: string | null; selection: string[] };
/** `changes` counts what the person has changed, so a save knows whether more came after it. */
export type FrameBytes = { bytes: ArrayBuffer; changes: number };

export type FrameMessage =
  | { id: number; ok: true; value: unknown }
  | { id: number; ok: false; error: string }
  | { event: 'ready' }
  /** The person changed the workbook. What `run` changes is not reported. */
  | { event: 'changed'; changes: number }
  | { event: 'failed'; error: string };
