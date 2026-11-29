// Markup a browser would restructure is a compile error, located at the first such template.
export const fine = <div>fine</div>;
export const invalid = <div><td>cell</td></div>;
export const alsoInvalid = <p><div>block in p</div></p>;
