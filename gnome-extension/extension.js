import Gio from "gi://Gio";
import GLib from "gi://GLib";
import Meta from "gi://Meta";
import { Extension } from "resource:///org/gnome/shell/extensions/extension.js";

const BUS_NAME = "dev.ywhisp.Shell";
const OBJECT_PATH = "/dev/ywhisp/Shell";

const IFACE_XML = `
<node>
  <interface name="dev.ywhisp.Shell">
    <method name="ListWindows">
      <arg name="windows" type="aa{sv}" direction="out"/>
    </method>
    <method name="FocusWindow">
      <arg name="handle" type="s" direction="in"/>
      <arg name="focused" type="b" direction="out"/>
    </method>
    <method name="CloseFocusedWindow">
      <arg name="closed" type="b" direction="out"/>
    </method>
  </interface>
</node>`;

class ShellBridge {
  ListWindows() {
    return [listWindows()];
  }

  FocusWindow(handle) {
    const window = findWindow(handle);
    if (!window) {
      return [false];
    }
    const time = global.get_current_time();
    window.activate(time);
    return [true];
  }

  CloseFocusedWindow() {
    const window = global.display.get_focus_window();
    if (!window) {
      return [false];
    }
    window.delete(global.get_current_time());
    return [true];
  }
}

export default class YwhispShellExtension extends Extension {
  enable() {
    this._bridge = new ShellBridge();
    this._dbusObject = Gio.DBusExportedObject.wrapJSObject(IFACE_XML, this._bridge);
    this._dbusObject.export(Gio.DBus.session, OBJECT_PATH);
    this._ownerId = Gio.bus_own_name_on_connection(
      Gio.DBus.session,
      BUS_NAME,
      Gio.BusNameOwnerFlags.REPLACE,
      null,
      null,
    );
  }

  disable() {
    if (this._ownerId) {
      Gio.bus_unown_name(this._ownerId);
      this._ownerId = 0;
    }
    if (this._dbusObject) {
      this._dbusObject.unexport();
      this._dbusObject = null;
    }
    this._bridge = null;
  }
}

function listWindows() {
  return global
    .get_window_actors()
    .map((actor) => actor.meta_window)
    .filter((window) => window && !window.skip_taskbar)
    .map((window) => {
      const appId = window.get_gtk_application_id?.() ?? "";
      const wmClass = window.get_wm_class?.() ?? "";
      return {
        handle: new GLib.Variant("s", windowHandle(window)),
        title: new GLib.Variant("s", window.get_title() ?? ""),
        appId: new GLib.Variant("s", appId),
        wmClass: new GLib.Variant("s", wmClass),
        focused: new GLib.Variant("b", window.has_focus()),
      };
    });
}

function findWindow(handle) {
  return global
    .get_window_actors()
    .map((actor) => actor.meta_window)
    .find((window) => window && windowHandle(window) === handle);
}

function windowHandle(window) {
  const stableSequence = window.get_stable_sequence?.();
  if (stableSequence !== undefined && stableSequence !== null) {
    return `stable:${stableSequence}`;
  }
  if (window.get_id && window.get_client_type() === Meta.WindowClientType.X11) {
    return `x11:${window.get_id()}`;
  }
  return `title:${window.get_title() ?? ""}`;
}
