// Several compile errors in class properties: the first is reported (legacy's DOM transform
// went on lowering every class property's root after an error and reported the last one).
export class A {
  a = <div classList={{ a: 1 }} />;
  m() {
    return <s classList={{ m: 1 }} />;
  }
  b = class {
    c = () => <span classList={{ c: 1 }} />;
  };
  d = () => <i classList={{ d: 1 }} />;
}
export const e = <p classList={{ e: 1 }} />;
