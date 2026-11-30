// An import or export as a label's or a branch's body is not JavaScript, but oxc parses it.
// Legacy does not see the import's bindings, so `Errored` is taken for the built-in and
// imported from the renderer; the rebuild refuses it as it refuses one in a function body.
// Found by fuzzing (seed 0x7, #60105).
r: import { Errored } from "";
declare const l: boolean;
declare const IdentityProvider: any;

export default function () {
  return (
    <Errored fallback={() => <div s="" />}>
      <IdentityProvider>
        <r L={l} />
      </IdentityProvider>
    </Errored>
  );
}
