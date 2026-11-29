// Legacy's DOM transform lowers every class property's root after an error, in enclosing
// classes too; a method's statements and other statements stop.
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
