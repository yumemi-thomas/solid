// Legacy never learns `value`: its declarator splits off ahead of the element's setup. The
// static-values fact does not model that, so the module falls back.
function split() {
  const value = "x", element = <my-element>setup</my-element>;
  return [element, <p>{value}</p>];
}
