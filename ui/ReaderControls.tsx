import { Text, View } from "nsh";
import { Button, Input, Select, type InputProps, type SelectProps } from "nsh/base";

const feedback = "transition-colors duration-150 ease-out motion-reduce:transition-none focus-visible:ring-2 focus-visible:ring-ring";

export function ReaderButton(props: {
  label: string;
  variant?: "primary" | "quiet" | "row" | "link";
  accessibilityLabel?: string;
  selected?: boolean;
  disabled?: boolean;
  busy?: boolean;
  testID?: string;
  onPress: () => void;
}) {
  const variant = () => props.variant ?? "quiet";
  return (
    <Button
      class={`justify-center rounded-(--radius) ${feedback}`}
      classList={{
        "h-9 bg-primary px-4 hover:bg-primary-hover active:opacity-90": variant() === "primary",
        "min-h-8 px-3 hover:bg-muted active:bg-accent": variant() === "quiet",
        "min-h-9 w-full px-3 hover:bg-muted active:bg-accent": variant() === "row",
        "min-h-8 max-w-full bg-muted px-2 hover:bg-accent active:bg-accent": variant() === "link",
        "bg-accent": !!props.selected,
      }}
      selected={props.selected}
      disabled={props.disabled}
      busy={props.busy}
      accessibilityLabel={props.accessibilityLabel ?? props.label}
      role={variant() === "link" ? "link" : undefined}
      testID={props.testID}
      onPress={() => props.onPress()}
    >
      <Text
        class="text-sm font-medium"
        classList={{
          "text-primary-foreground": variant() === "primary",
          "text-accent-foreground": !!props.selected,
          "text-muted-foreground": variant() === "quiet" && !props.selected,
          "truncate": variant() === "row",
          "text-primary": variant() === "link",
        }}
      >
        {props.label}
      </Text>
    </Button>
  );
}

export function ReaderSearch(
  props: Pick<InputProps, "testID" | "value" | "onChange" | "onSubmit" | "autoFocus" | "accessibilityLabel">,
) {
  return (
    <Input
      testID={props.testID}
      class={`h-9 min-w-0 flex-1 rounded-(--radius) border border-input bg-background px-3 ${feedback}`}
      value={props.value}
      placeholder="输入单词或短语"
      accessibilityLabel={props.accessibilityLabel ?? "查词"}
      autoFocus={props.autoFocus}
      onChange={props.onChange}
      onSubmit={props.onSubmit}
    />
  );
}

export function ReaderSelect(
  props: Pick<SelectProps, "testID" | "items" | "value" | "disabled" | "onChange"> & { label: string; valueLabel: string },
) {
  return (
    <Select
      testID={props.testID}
      items={props.items}
      value={props.value}
      disabled={props.disabled}
      onChange={props.onChange}
      accessibilityLabel={props.label}
      align="end"
      cover={false}
      offset={6}
      margin={12}
      popupClass="min-w-72 rounded-(--radius) border border-border bg-background p-1 shadow-lg"
      itemClass="min-h-8 rounded-(--radius) px-2 text-sm text-foreground hover:bg-muted focus:bg-muted selected:bg-accent selected:text-accent-foreground"
      trigger={
        <View class={`min-h-8 flex-row items-center gap-2 rounded-(--radius) px-2 hover:bg-muted active:bg-accent ${feedback}`}>
          <Text class="min-w-0 flex-1 truncate text-sm font-medium">{props.valueLabel}</Text>
          <Text class="text-sm text-muted-foreground" accessible={false}>⌄</Text>
        </View>
      }
    />
  );
}
