import { Icon } from "./icons";

export function Button(props: { label: string }) {
  return (
    <span>
      {props.label}
      <Icon />
    </span>
  );
}
