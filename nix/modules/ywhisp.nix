{ config, lib, pkgs, ywhispPackages ? null, ... }:

let
  cfg = config.services.ywhisp;
  generatedConfigFile = pkgs.writeText "ywhisp-config.toml" cfg.configText;
  effectiveConfigFile =
    if cfg.configFile != null then cfg.configFile
    else if cfg.configText != null then generatedConfigFile
    else null;
in
{
  options.services.ywhisp = {
    enable = lib.mkEnableOption "ywhisp desktop input daemon";

    package = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = if ywhispPackages != null then ywhispPackages.ywhispd else null;
      defaultText = lib.literalExpression "inputs.ywhisp.packages.${pkgs.system}.ywhispd";
      description = "ywhispd package to run as a systemd user service.";
    };

    gnomeExtensionPackage = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = if ywhispPackages != null then ywhispPackages.gnomeExtension else null;
      defaultText = lib.literalExpression "inputs.ywhisp.packages.${pkgs.system}.gnomeExtension";
      description = "GNOME Shell extension package that exposes dev.ywhisp.Shell.";
    };

    installGnomeExtension = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Install the ywhisp GNOME Shell extension package system-wide.";
    };

    enableGnomeExtension = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Manage GNOME Shell enabled-extensions through dconf and enable ywhisp.";
    };

    gnomeEnabledExtensions = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ "shell@ywhisp.local" ];
      description = "Complete GNOME Shell enabled-extensions list used when enableGnomeExtension is true.";
    };

    openFirewall = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Open the ywhisp HTTPS/WebSocket port in the local firewall.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 9443;
      description = "TCP port used by the daemon.";
    };

    listenAddress = lib.mkOption {
      type = lib.types.str;
      default = "0.0.0.0";
      description = "Address ywhispd listens on.";
    };

    certFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "TLS certificate file used by ywhispd.";
    };

    keyFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "TLS private key file used by ywhispd.";
    };

    mockFifo = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional FIFO path for mock pointer event injection.";
    };

    whisperModel = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "whisper.cpp model file used for speech recognition.";
    };

    whisperLanguage = lib.mkOption {
      type = lib.types.str;
      default = "ja";
      description = "Language code passed to whisper.cpp. Use auto for language detection.";
    };

    mockTranscript = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Optional fixed transcript for development without a whisper model.";
    };

    wlCopyCommand = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional wl-copy command path used for text insertion.";
    };

    wlPasteCommand = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional wl-paste command path used to restore the clipboard.";
    };

    dryRunText = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Log text insertion and deletion instead of changing desktop text.";
    };

    configFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional ywhisp command dictionary config.toml.";
    };

    configText = lib.mkOption {
      type = lib.types.nullOr lib.types.lines;
      default = null;
      example = ''
        [[commands]]
        phrase = "ブラウザを開く"
        [commands.action]
        type = "launch"
        desktop_id = "firefox.desktop"
      '';
      description = "Inline ywhisp command dictionary config.toml.";
    };

    dryRunCommands = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Log voice command actions instead of launching apps, shortcuts, or D-Bus calls.";
    };

    logLevel = lib.mkOption {
      type = lib.types.str;
      default = "ywhispd=info,tower_http=info";
      description = "RUST_LOG value for the ywhispd user service.";
    };

    users = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [];
      example = [ "ike" ];
      description = "Users that should be added to the input group for /dev/uinput access.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.package != null;
        message = "services.ywhisp.package must be set until ywhispd is added to nixpkgs.";
      }
      {
        assertion = cfg.certFile != null && cfg.keyFile != null;
        message = "services.ywhisp.certFile and services.ywhisp.keyFile are required.";
      }
      {
        assertion = !(cfg.configFile != null && cfg.configText != null);
        message = "services.ywhisp.configFile and services.ywhisp.configText are mutually exclusive.";
      }
    ];

    services.udev.extraRules = ''
      KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
    '';

    users.users = lib.genAttrs cfg.users (_name: {
      extraGroups = [ "input" ];
    });

    networking.firewall.allowedTCPPorts = lib.mkIf cfg.openFirewall [ cfg.port ];

    environment.systemPackages =
      lib.optionals (cfg.package != null) [ cfg.package ]
      ++ lib.optionals (cfg.installGnomeExtension && cfg.gnomeExtensionPackage != null) [
        cfg.gnomeExtensionPackage
      ];

    programs.dconf = lib.mkIf cfg.enableGnomeExtension {
      enable = true;
      profiles.user.databases = [
        {
          settings."org/gnome/shell".enabled-extensions = cfg.gnomeEnabledExtensions;
        }
      ];
    };

    systemd.user.services.ywhispd = lib.mkIf (cfg.package != null) {
      description = "ywhisp phone input daemon";
      wantedBy = [ "default.target" ];
      after = [ "graphical-session.target" ];
      partOf = [ "graphical-session.target" ];
      environment = {
        RUST_LOG = cfg.logLevel;
      };
      serviceConfig = {
        ExecStart = lib.escapeShellArgs ([
          "${lib.getExe cfg.package}"
          "--listen-address"
          cfg.listenAddress
          "--listen-port"
          (toString cfg.port)
          "--static-dir"
          "${cfg.package}/share/ywhisp/pwa"
          "--cert"
          (toString cfg.certFile)
          "--key"
          (toString cfg.keyFile)
        ]
        ++ lib.optionals (cfg.mockFifo != null) [ "--mock-fifo" (toString cfg.mockFifo) ]
        ++ lib.optionals (cfg.whisperModel != null) [ "--whisper-model" (toString cfg.whisperModel) ]
        ++ [ "--whisper-language" cfg.whisperLanguage ]
        ++ lib.optionals (cfg.mockTranscript != null) [ "--mock-transcript" cfg.mockTranscript ]
        ++ lib.optionals (cfg.wlCopyCommand != null) [ "--wl-copy" (toString cfg.wlCopyCommand) ]
        ++ lib.optionals (cfg.wlPasteCommand != null) [ "--wl-paste" (toString cfg.wlPasteCommand) ]
        ++ lib.optionals cfg.dryRunText [ "--dry-run-text" ]
        ++ lib.optionals (effectiveConfigFile != null) [ "--config" (toString effectiveConfigFile) ]
        ++ lib.optionals cfg.dryRunCommands [ "--dry-run-commands" ]);
        Restart = "on-failure";
        RestartSec = "2s";
        StandardOutput = "journal";
        StandardError = "journal";
        NoNewPrivileges = true;
        PrivateTmp = true;
        LockPersonality = true;
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        SystemCallArchitectures = "native";
      };
    };
  };
}
