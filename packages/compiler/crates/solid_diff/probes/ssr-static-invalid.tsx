// Markup a browser would restructure is a compile error, reported for the first root lowered.
export const fine = <div>fine</div>;
export const invalid = (
  <p>
    <div>block in a paragraph</div>
  </p>
);
export const later = <table><div>also invalid</div></table>;
