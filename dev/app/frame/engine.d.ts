/** What the frame calls on the engine directly (`dev/engine-v1/src/lib.rs`). */
declare module '@mog-sdk/wasm' {
  export function office_scripts(): string[];
  export function office_open(documentId: string): number;
  export function office_apply(session: number, operations: string): string;
  export function office_close(session: number): void;
}
