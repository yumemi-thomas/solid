import { render } from "@solidjs/web";

export const App = () => <div />;
const shell = () => (
  <>
    <body>{App()}</body>
  </>
);
render(shell, document);
