import type { ComponentProps } from "react";
import { SettingsWindow } from "./settings/SettingsWindow";
import { SourceMenu } from "./SourceMenu";
import { StatisticsWindow } from "./StatisticsWindow";

type MenuProps = Omit<ComponentProps<typeof SourceMenu>, "statistics">;

/** The Settings and Statistics windows with their More options menu, in one
 * chunk that the HUD and picture windows never load. */
export function Settings({
  menu,
  ...props
}: Omit<ComponentProps<typeof SettingsWindow>, "sourceMenu"> & {
  menu: MenuProps;
}) {
  return (
    <SettingsWindow
      {...props}
      sourceMenu={<SourceMenu statistics={false} {...menu} />}
    />
  );
}

export function Statistics({
  menu,
  ...props
}: Omit<ComponentProps<typeof StatisticsWindow>, "sourceMenu"> & {
  menu: MenuProps;
}) {
  return (
    <StatisticsWindow
      {...props}
      sourceMenu={<SourceMenu statistics {...menu} />}
    />
  );
}
