// The removed attribute is reported before the fragment child of the same root.
declare const x: boolean;
export const a = (
  <div>
    <>x</>
    <p classList={{ on: x }} />
  </div>
);
