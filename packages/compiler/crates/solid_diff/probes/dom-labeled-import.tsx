// An import or export as a label's or a branch's body is not JavaScript, but oxc parses it.
// Legacy did not see the import's bindings, so `Errored` was taken for the built-in and
// imported from the renderer. It is a compile error, as one in a function body is
// (`solid/module-declaration-position`). Found by fuzzing (seed 0x7, #60105).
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
