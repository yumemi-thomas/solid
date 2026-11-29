// `@try` with `@pending`, `@catch (err, reset)`, a bare `@catch` next to a user binding `_e`.
import { Profile } from "./profile.js";

export const Full = () => @try {
  <Profile id={1} />
} @pending {
  <p>Loading</p>
} @catch (err, reset) {
  <button onClick={() => reset()}>{err().message}</button>
};

export function Bare() @{
  const _e = "user binding";
  @try {
    <Profile id={2} />
  } @catch {
    <p>{_e}</p>
  }
}

export const PendingOnly = () => @try { <Profile id={3} /> } @pending { <p>wait</p> };
