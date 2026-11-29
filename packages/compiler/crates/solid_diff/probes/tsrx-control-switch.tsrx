// `@switch` with and without `@default`.
export const Status = ({ status }) => @switch (status) {
  @case "loading": {
    <p>Loading</p>
  }
  @case "error": {
    <p class="error">Failed</p>
  }
  @default: {
    <p>Done</p>
  }
};

export function Kind({ kind }) @{
  <header>
    @switch (kind()) {
      @case 1: {
        <h1>one</h1>
      }
      @case 2: {
        <h2>two</h2>
      }
    }
  </header>
}
