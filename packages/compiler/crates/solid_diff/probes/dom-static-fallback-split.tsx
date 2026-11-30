// `value` is learned like any declarator (legacy split it off ahead of the element's setup and
// never learned it): `<p>x`.
function split() {
  const value = "x", element = <my-element>setup</my-element>;
  return [element, <p>{value}</p>];
}
