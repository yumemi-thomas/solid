// A destructured `@catch` binding.
export const View = () => @try {
  <div />
} @catch ({ message }) {
  <p>{message}</p>
};
