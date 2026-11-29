// Dynamic mode: a universal element in a fully static DOM subtree is an error too.
export const a = (
  <div>
    <p>
      <b>text</b>
      <view />
    </p>
  </div>
);
