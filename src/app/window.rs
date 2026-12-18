//! A janela de gerenciamento, aberta pelo ícone da bandeja.
//!
//! Esquerda: o rack, uma linha por instância com LED de estado. Direita: a
//! instância selecionada (ações, containers, logs) ou o formulário de criação.
//! Embaixo: o console com tudo que o app fez.

use std::rc::Rc;

use eframe::egui::{
    self, Align, Color32, Layout, RichText, Sense, Stroke, StrokeKind, Ui, ViewportCommand,
};
use srv_local::manager::{Health, Status};
use srv_local::manifest::{Hook, RouteAccess};
use srv_local::scaffold::NewInstance;

use super::Shell;
use super::backend::{Job, LineKind, Secret};
use super::icon::{self, Led};
use super::theme::{self, AMBER, AMBER_DIM, BG, LINE, PANEL, RAISED, RED, TEXT, TEXT_DIM};

/// Abre a janela e só volta quando ela fecha. `true` se o usuário pediu para sair.
pub fn run(shell: &Rc<Shell>) -> eframe::Result<()> {
    open(shell, None)
}

/// Pedido de snapshot: onde salvar e o que mostrar.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub path: std::path::PathBuf,
    pub select: Option<String>,
    /// `new` (formulário de criação), `cloudflare` ou vazio (ficha).
    pub view: String,
}

pub fn open(shell: &Rc<Shell>, snapshot: Option<Snapshot>) -> eframe::Result<()> {
    let size = 64;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("srv-local")
        .with_app_id("srv-local")
        .with_inner_size([1040.0, 680.0])
        .with_min_inner_size([780.0, 480.0])
        .with_icon(egui::IconData {
            rgba: icon::render(Led::Ok, size),
            width: size,
            height: size,
        });
    if snapshot.is_some() {
        // Fora da tela: renderiza sem aparecer para quem está usando o PC.
        viewport = viewport
            .with_position([-4000.0, -4000.0])
            .with_taskbar(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let shell = shell.clone();
    eframe::run_native(
        "srv-local",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            shell.backend.waker.set_egui(Some(cc.egui_ctx.clone()));
            shell.backend.state().window_open = true;
            let mut window = Window::new(shell);
            if let Some(snap) = snapshot {
                window.selected = snap.select.clone();
                if snap.view == "cloudflare" {
                    window.view = View::Cloudflare;
                }
                if snap.view == "new" {
                    window.view = View::New;
                    window.form = NewForm {
                        name: "blog".into(),
                        description: "Meu blog".into(),
                        image: "nginx:alpine".into(),
                        port: "80".into(),
                        subdomain: "blog".into(),
                        enabled: true,
                    };
                }
                window.snapshot = Some((snap, 0));
            }
            Ok(Box::new(window))
        }),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    Instance,
    Logs,
    New,
    Cloudflare,
}

#[derive(Default)]
struct NewForm {
    name: String,
    description: String,
    image: String,
    port: String,
    subdomain: String,
    enabled: bool,
}

struct Window {
    shell: Rc<Shell>,
    selected: Option<String>,
    view: View,
    form: NewForm,
    form_error: Option<String>,
    confirm_remove: Option<(String, bool)>,
    root_input: String,
    /// Token da Cloudflare sendo digitado; limpo ao enviar.
    cf_token: String,
    /// Mostra o token em claro no campo.
    cf_show: bool,
    /// Já pediu a lista de zonas nesta conexão.
    zones_requested: bool,
    /// Modo snapshot e quantos quadros já foram desenhados.
    snapshot: Option<(Snapshot, u32)>,
    snapshot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Window {
    fn new(shell: Rc<Shell>) -> Self {
        Self {
            shell,
            selected: None,
            view: View::Instance,
            form: NewForm {
                enabled: true,
                ..NewForm::default()
            },
            form_error: None,
            confirm_remove: None,
            root_input: String::new(),
            cf_token: String::new(),
            cf_show: false,
            zones_requested: false,
            snapshot: None,
            snapshot_done: Default::default(),
        }
    }

    fn submit(&self, job: Job) {
        self.shell.backend.submit(job);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.shell.backend.waker.set_egui(None);
        self.shell.backend.state().window_open = false;
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Comandos da bandeja enquanto a janela está aberta.
        for cmd in self.shell.drain() {
            match cmd {
                super::Flow::Open => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                super::Flow::Quit => {
                    self.shell.quit.set(true);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                super::Flow::Continue => {}
            }
        }
        self.shell.update_tray();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Selecionar a instância recém-criada.
        if let Some(created) = self.shell.backend.state().created.take() {
            self.selected = Some(created);
            self.view = View::Instance;
        }

        egui::Panel::top("header")
            .exact_size(46.0)
            .frame(strip_frame())
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("console")
            .resizable(true)
            .default_size(170.0)
            .min_size(70.0)
            .frame(strip_frame())
            .show(ui, |ui| self.console(ui));
        egui::Panel::left("rack")
            .resizable(true)
            .default_size(430.0)
            .min_size(340.0)
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| self.rack(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ui, |ui| match self.view {
                View::New => self.new_form(ui),
                View::Logs => self.logs(ui),
                View::Cloudflare => self.cloudflare(ui),
                View::Instance => self.detail(ui),
            });

        if let Some((snap, frames)) = &mut self.snapshot {
            *frames += 1;
            let loaded = self.shell.backend.state().last_refresh.is_some();
            if loaded && *frames == 20 {
                let path = snap.path.clone();
                let done = self.snapshot_done.clone();
                let waker = ctx.clone();
                ctx.request_screenshot(move |image| {
                    if let Err(err) = super::snapshot::save_png(&path, &image) {
                        eprintln!("erro salvando snapshot: {err:#}");
                    }
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                    waker.request_repaint();
                });
            }
            if self.snapshot_done.load(std::sync::atomic::Ordering::SeqCst) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint();
        }

        // LEDs piscando enquanto algo está subindo ou trabalhando.
        let s = self.shell.backend.state();
        if s.busy.is_some() || s.statuses.iter().any(|st| st.health == Health::Starting) {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

fn strip_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(egui::Margin::symmetric(16, 8))
}

// ---------------------------------------------------------------- cabeçalho

impl Window {
    fn header(&mut self, ui: &mut Ui) {
        let s = self.shell.backend.state();
        let time = ui.input(|i| i.time);
        let mut install_update = false;
        ui.horizontal_centered(|ui| {
            ui.label(
                RichText::new("SRV-LOCAL")
                    .font(theme::strong(17.0))
                    .color(AMBER),
            );
            ui.label(
                RichText::new(format!("v{}", srv_local::VERSION))
                    .font(theme::mono(11.0))
                    .color(TEXT_DIM),
            );
            // Versão nova: etiqueta âmbar cheia, como um aviso no painel do rack.
            if let Some(version) = s.app_update.available() {
                install_update = ui
                    .add(
                        egui::Label::new(
                            RichText::new(format!(" ▲ {version} · ATUALIZAR "))
                                .font(theme::strong(11.0))
                                .color(BG)
                                .background_color(AMBER),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_text("Baixa a versão nova e reabre o app. Os containers continuam.")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            }
            divider(ui);
            match &s.domain {
                Some(domain) => kv(ui, "DOMÍNIO", domain),
                None => {
                    // Sem domínio nada é publicado: o cabeçalho chama a atenção.
                    led_dot(ui, RED, false, time);
                    let clicked = ui
                        .add(
                            egui::Label::new(
                                RichText::new("DOMÍNIO · ESCOLHER")
                                    .font(theme::strong(11.5))
                                    .color(AMBER),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text("Nenhum domínio escolhido: o túnel não sobe.")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked();
                    if clicked {
                        self.view = View::Cloudflare;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (led, label) = match s.engine {
                    Some(true) => (AMBER, "DOCKER"),
                    Some(false) => (RED, "DOCKER PARADO"),
                    None => (TEXT_DIM, "DOCKER …"),
                };
                ui.label(RichText::new(label).font(theme::strong(11.5)).color(TEXT));
                led_dot(ui, led, false, time);
                divider(ui);
                let (cf_led, cf_label) = if s.cloudflare {
                    (AMBER, "CLOUDFLARE")
                } else {
                    (TEXT_DIM, "CLOUDFLARE · CONECTAR")
                };
                let clicked = ui
                    .add(
                        egui::Label::new(
                            RichText::new(cf_label)
                                .font(theme::strong(11.5))
                                .color(TEXT),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                led_dot(ui, cf_led, false, time);
                if clicked {
                    self.view = View::Cloudflare;
                }
                if let Some(busy) = &s.busy {
                    divider(ui);
                    let queued = if s.queued > 0 {
                        format!("  +{} na fila", s.queued)
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!("{}{queued}", busy.to_uppercase()))
                            .font(theme::strong(11.5))
                            .color(AMBER),
                    );
                    led_dot(ui, AMBER, true, time);
                }
            });
        });
        drop(s);
        if install_update {
            self.shell.backend.submit(Job::InstallAppUpdate);
        }
    }

    // ---------------------------------------------------------------- console

    fn console(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            caption(ui, "CONSOLE");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "ABRIR LOG", Tone::Plain).clicked()
                    && let Ok(path) = srv_local::journal::path()
                {
                    let _ = open::that_detached(path);
                }
            });
        });
        rule(ui);
        let s = self.shell.backend.state();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if s.console.is_empty() {
                    ui.label(RichText::new("— nada ainda —").color(TEXT_DIM));
                }
                for line in &s.console {
                    ui.horizontal_top(|ui| {
                        ui.label(
                            RichText::new(line.at.format("%H:%M:%S").to_string())
                                .font(theme::mono(11.5))
                                .color(TEXT_DIM),
                        );
                        let color = match line.kind {
                            LineKind::Step => AMBER,
                            LineKind::Ok => AMBER,
                            LineKind::Error => RED,
                            LineKind::Info => TEXT,
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(&line.text)
                                    .font(theme::mono(11.5))
                                    .color(color),
                            )
                            .wrap(),
                        );
                    });
                }
            });
    }

    // ---------------------------------------------------------------- rack

    fn rack(&mut self, ui: &mut Ui) {
        let s = self.shell.backend.state();
        let time = ui.input(|i| i.time);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            caption(ui, &format!("RACK · {:02} INSTÂNCIAS", s.statuses.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                if flat_button(ui, "+ NOVA", Tone::Amber).clicked() {
                    self.view = View::New;
                    self.form_error = None;
                }
            });
        });
        ui.add_space(8.0);
        rule(ui);

        if let Some(err) = &s.root_error {
            let err = err.clone();
            drop(s);
            self.root_setup(ui, &err);
            return;
        }

        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, st) in s.statuses.iter().enumerate() {
                    let selected = self.selected.as_deref() == Some(st.instance.name.as_str())
                        && self.view != View::New;
                    let domain = s.domain.as_deref();
                    if rack_row(ui, i + 1, st, selected, domain, time).clicked() {
                        clicked = Some(st.instance.name.clone());
                    }
                }
                for (path, problem) in &s.problems {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(format!(
                                "erro · {}: {problem}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ))
                            .font(theme::mono(11.5))
                            .color(RED),
                        );
                    });
                }
            });
        if let Some(name) = clicked {
            self.selected = Some(name);
            self.view = View::Instance;
            self.confirm_remove = None;
        }
    }

    fn root_setup(&mut self, ui: &mut Ui, err: &str) {
        ui.add_space(12.0);
        ui.indent("root", |ui| {
            ui.label(
                RichText::new("SEM PASTA DE INSTÂNCIAS")
                    .font(theme::strong(13.0))
                    .color(RED),
            );
            ui.add(egui::Label::new(RichText::new(err).color(TEXT_DIM)).wrap());
            ui.add_space(8.0);
            caption(ui, "PASTA");
            ui.add(
                egui::TextEdit::singleline(&mut self.root_input)
                    .hint_text(r"C:\Users\…\srv-local")
                    .desired_width(f32::INFINITY),
            );
            if flat_button(ui, "GRAVAR", Tone::Amber).clicked()
                && !self.root_input.trim().is_empty()
            {
                self.submit(Job::SetRoot(self.root_input.trim().into()));
            }
        });
    }

    // ---------------------------------------------------------------- detalhe

    fn detail(&mut self, ui: &mut Ui) {
        let status = {
            let s = self.shell.backend.state();
            self.selected
                .as_ref()
                .and_then(|n| s.statuses.iter().find(|st| &st.instance.name == n).cloned())
                .or_else(|| s.statuses.first().cloned())
        };
        let Some(st) = status else {
            ui.label(RichText::new("Nenhuma instância.").color(TEXT_DIM));
            return;
        };
        let name = st.instance.name.clone();
        let mf = &st.instance.manifest;
        let busy = self.shell.backend.state().busy.is_some();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(name.to_uppercase())
                    .font(theme::strong(22.0))
                    .color(TEXT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (color, label) = health_style(st.health);
                ui.label(RichText::new(label).font(theme::strong(12.0)).color(color));
            });
        });
        if !mf.description.is_empty() {
            ui.label(RichText::new(&mf.description).color(TEXT_DIM));
        }
        ui.add_space(10.0);
        rule(ui);
        ui.add_space(8.0);

        // Ficha técnica.
        let domain = self.shell.backend.state().domain.clone();
        egui::Grid::new("ficha")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                caption(ui, "TIPO");
                ui.label(if st.instance.is_gateway() {
                    "gateway"
                } else {
                    "app"
                });
                ui.end_row();
                caption(ui, "BOOT");
                ui.label(if mf.enabled {
                    RichText::new("ligada — sobe no login").color(AMBER)
                } else {
                    RichText::new("desligada").color(TEXT_DIM)
                });
                ui.end_row();
                caption(ui, "ORDEM");
                ui.label(mf.order.to_string());
                ui.end_row();
                caption(ui, "ROTA");
                match (&mf.route, &domain) {
                    (Some(route), Some(domain)) => {
                        let url = format!("https://{}.{domain}", route.subdomain);
                        ui.horizontal(|ui| {
                            // O eframe aqui não liga o recurso `links`, então
                            // `hyperlink_to` não abriria nada.
                            if ui
                                .link(RichText::new(&url).color(AMBER))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                let _ = open::that_detached(&url);
                            }
                            ui.label(
                                RichText::new(format!("→ {}", route.upstream)).color(TEXT_DIM),
                            );
                        });
                    }
                    (Some(_), None) => {
                        ui.label(RichText::new("sem domínio: não publicada").color(RED));
                    }
                    (None, domain) => {
                        ui.label(match (st.instance.is_gateway(), domain) {
                            (true, Some(d)) => format!("*.{d}"),
                            (true, None) => "sem domínio: o túnel não sobe".into(),
                            (false, _) => "interna (sem subdomínio)".into(),
                        });
                    }
                }
                ui.end_row();
                if let Some(access) = mf.route.as_ref().and_then(|r| r.access.as_ref()) {
                    caption(ui, "ACESSO");
                    ui.label(
                        RichText::new(access_summary(access))
                            .font(theme::mono(12.0))
                            .color(AMBER_DIM),
                    );
                    ui.end_row();
                }
                caption(ui, "PASTA");
                if ui
                    .link(RichText::new(st.instance.dir.display().to_string()).color(TEXT))
                    .clicked()
                {
                    let _ = open::that_detached(&st.instance.dir);
                }
                ui.end_row();
            });

        let hook_list: Vec<_> = mf.hooks.entries().collect();
        if !hook_list.is_empty() {
            ui.add_space(12.0);
            caption(ui, &format!("HOOKS · {:02}", hook_list.len()));
            ui.add_space(4.0);
            egui::Grid::new("hooks")
                .num_columns(2)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for (event, hook) in &hook_list {
                        caption(ui, event.name());
                        let mut text = hook_text(hook);
                        if let Some(cwd) = hook.cwd() {
                            text.push_str(&format!("  · cwd {cwd}"));
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(text).font(theme::mono(11.5)).color(TEXT),
                            )
                            .wrap(),
                        );
                        ui.end_row();
                    }
                });
        }

        ui.add_space(14.0);
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                let down = matches!(st.health, Health::Down | Health::Unknown);
                if down {
                    if flat_button(ui, "► SUBIR", Tone::Amber).clicked() {
                        self.submit(Job::Up(name.clone()));
                    }
                } else if flat_button(ui, "■ PARAR", Tone::Plain).clicked() {
                    self.submit(Job::Down(name.clone()));
                }
                if flat_button(ui, "REINICIAR", Tone::Plain).clicked() {
                    self.submit(Job::Restart(name.clone()));
                }
                if flat_button(ui, "↓ ATUALIZAR", Tone::Plain)
                    .on_hover_text("docker compose pull + up")
                    .clicked()
                {
                    self.submit(Job::Update(name.clone()));
                }
                if !st.instance.is_gateway() {
                    let (label, tone) = if mf.enabled {
                        ("DESLIGAR", Tone::Plain)
                    } else {
                        ("LIGAR", Tone::Amber)
                    };
                    if flat_button(ui, label, tone)
                        .on_hover_text("liga/desliga do boot e do gateway")
                        .clicked()
                    {
                        self.submit(Job::SetEnabled(name.clone(), !mf.enabled));
                    }
                }
                if flat_button(ui, "LOGS", Tone::Plain).clicked() {
                    self.view = View::Logs;
                    self.submit(Job::Logs(name.clone()));
                }
                if flat_button(ui, ".ENV", Tone::Plain).clicked() {
                    let env = st.instance.env_file();
                    if !env.exists() {
                        let _ = std::fs::write(&env, "");
                    }
                    let _ = open::that_detached(env);
                }
                if !st.instance.is_gateway() && flat_button(ui, "REMOVER", Tone::Red).clicked() {
                    self.confirm_remove = Some((name.clone(), false));
                }
            });
        });

        if let Some((target, volumes)) = &mut self.confirm_remove
            && *target == name
        {
            ui.add_space(10.0);
            let mut go = false;
            let mut cancel = false;
            egui::Frame::new()
                .stroke(Stroke::new(1.0, RED))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("REMOVER {}?", name.to_uppercase()))
                            .font(theme::strong(13.0))
                            .color(RED),
                    );
                    ui.label(
                        RichText::new(
                            "Para os containers e move a pasta para _removidas/, na pasta de instâncias. Nada é apagado do disco.",
                        )
                        .color(TEXT_DIM),
                    );
                    ui.checkbox(volumes, "apagar também os volumes do Docker (dados)");
                    ui.horizontal(|ui| {
                        go = flat_button(ui, "CONFIRMAR", Tone::Red).clicked();
                        cancel = flat_button(ui, "CANCELAR", Tone::Plain).clicked();
                    });
                });
            if go {
                let volumes = *volumes;
                self.submit(Job::Remove {
                    name: name.clone(),
                    volumes,
                });
                self.confirm_remove = None;
                self.selected = None;
            } else if cancel {
                self.confirm_remove = None;
            }
        }

        ui.add_space(16.0);
        caption(ui, &format!("CONTAINERS · {:02}", st.containers.len()));
        rule(ui);
        if st.containers.is_empty() {
            ui.label(RichText::new("nenhum container").color(TEXT_DIM));
        }
        let time = ui.input(|i| i.time);
        egui::Grid::new("containers")
            .num_columns(4)
            .spacing([16.0, 6.0])
            .striped(false)
            .show(ui, |ui| {
                for c in &st.containers {
                    let (color, blink) = match (c.state.as_str(), c.health.as_str()) {
                        ("running", "unhealthy") | ("restarting", _) | ("dead", _) => (RED, false),
                        ("running", "starting") => (AMBER, true),
                        ("running", _) => (AMBER, false),
                        _ => (TEXT_DIM, false),
                    };
                    ui.horizontal(|ui| {
                        led_dot(ui, color, blink, time);
                        ui.label(RichText::new(&c.service).font(theme::strong(12.5)));
                    });
                    ui.label(RichText::new(&c.state).color(color));
                    ui.label(
                        RichText::new(if c.health.is_empty() {
                            "—"
                        } else {
                            &c.health
                        })
                        .color(TEXT_DIM),
                    );
                    ui.label(RichText::new(&c.status).color(TEXT_DIM));
                    ui.end_row();
                }
            });
    }

    // ---------------------------------------------------------------- logs

    fn logs(&mut self, ui: &mut Ui) {
        let name = self.selected.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("LOGS · {}", name.to_uppercase())).font(theme::strong(18.0)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "← VOLTAR", Tone::Plain).clicked() {
                    self.view = View::Instance;
                }
                if flat_button(ui, "ATUALIZAR", Tone::Amber).clicked() {
                    self.submit(Job::Logs(name.clone()));
                }
            });
        });
        rule(ui);
        let s = self.shell.backend.state();
        match s.logs.as_ref().filter(|l| l.instance == name) {
            None => {
                ui.label(RichText::new("buscando…").color(TEXT_DIM));
            }
            Some(logs) => {
                ui.label(
                    RichText::new(format!(
                        "últimas 400 linhas · {}",
                        logs.fetched.format("%H:%M:%S")
                    ))
                    .font(theme::mono(11.0))
                    .color(TEXT_DIM),
                );
                egui::ScrollArea::both()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&logs.text)
                                    .font(theme::mono(11.5))
                                    .color(TEXT),
                            )
                            .extend(),
                        );
                    });
            }
        }
    }

    // ---------------------------------------------------------------- nova

    fn new_form(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("NOVA INSTÂNCIA").font(theme::strong(22.0)));
        ui.label(
            RichText::new(
                "Cria a pasta com compose.yaml, srv.toml e .env. Depois é só editar à vontade.",
            )
            .color(TEXT_DIM),
        );
        ui.add_space(10.0);
        rule(ui);
        ui.add_space(8.0);
        let domain = self
            .shell
            .backend
            .state()
            .domain
            .clone()
            .unwrap_or_else(|| "(sem domínio)".into());
        let f = &mut self.form;
        egui::Grid::new("nova")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .show(ui, |ui| {
                caption(ui, "NOME");
                field(ui, &mut f.name, "blog");
                ui.end_row();
                caption(ui, "DESCRIÇÃO");
                field(ui, &mut f.description, "Meu blog");
                ui.end_row();
                caption(ui, "IMAGEM");
                field(ui, &mut f.image, "ghcr.io/eu/app:latest");
                ui.end_row();
                caption(ui, "PORTA");
                field(ui, &mut f.port, "8080 (dentro do container)");
                ui.end_row();
                caption(ui, "SUBDOMÍNIO");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut f.subdomain)
                            .hint_text("vazio = não publica")
                            .desired_width(200.0),
                    );
                    ui.label(RichText::new(format!(".{domain}")).color(TEXT_DIM));
                });
                ui.end_row();
                caption(ui, "BOOT");
                ui.checkbox(&mut f.enabled, "ligada: sobe agora e no login");
                ui.end_row();
            });
        if let Some(err) = &self.form_error {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("erro · {err}")).color(RED));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if flat_button(ui, "CRIAR", Tone::Amber).clicked() {
                match self.form_spec() {
                    Ok(spec) => {
                        self.submit(Job::Create(spec));
                        self.form = NewForm {
                            enabled: true,
                            ..NewForm::default()
                        };
                        self.form_error = None;
                        self.view = View::Instance;
                    }
                    Err(err) => self.form_error = Some(err),
                }
            }
            if flat_button(ui, "CANCELAR", Tone::Plain).clicked() {
                self.view = View::Instance;
                self.form_error = None;
            }
        });
    }

    fn cloudflare(&mut self, ui: &mut Ui) {
        let connected = self.shell.backend.state().cloudflare;
        ui.label(
            RichText::new("CLOUDFLARE")
                .font(theme::strong(20.0))
                .color(TEXT),
        );
        ui.label(
            RichText::new(
                "Com um API token, o srv-local cria o túnel, as rotas e o DNS de cada \
                 instância sozinho e passa o token do túnel ao cloudflared. Nada de \
                 painel nem de .env.",
            )
            .font(theme::mono(12.0))
            .color(TEXT_DIM),
        );
        ui.add_space(12.0);
        rule(ui);
        ui.add_space(12.0);
        if connected {
            ui.horizontal(|ui| {
                led_dot(ui, AMBER, false, 0.0);
                ui.label(
                    RichText::new("TOKEN GUARDADO NO GERENCIADOR DE CREDENCIAIS")
                        .font(theme::strong(12.0))
                        .color(AMBER),
                );
            });
            ui.add_space(18.0);
            self.zone_picker(ui);
            ui.add_space(16.0);
            let has_domain = self.shell.backend.state().domain.is_some();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(has_domain, |ui| {
                    if flat_button(ui, "SINCRONIZAR AGORA", Tone::Amber).clicked() {
                        self.submit(Job::Sync);
                    }
                });
                if flat_button(ui, "RELER ZONAS", Tone::Plain).clicked() {
                    self.submit(Job::LoadZones);
                }
                if flat_button(ui, "DESCONECTAR", Tone::Red).clicked() {
                    self.zones_requested = false;
                    self.submit(Job::CloudflareLogout);
                }
            });
            return;
        }
        self.zones_requested = false;
        if let Some(err) = self.shell.backend.state().zones_error.clone() {
            alarm(ui, "A CONEXÃO FALHOU", &err);
            ui.add_space(14.0);
        }
        caption(ui, "1 · CRIE UM API TOKEN COM");
        ui.add_space(4.0);
        for line in [
            "Conta  →  Cloudflare Tunnel         →  Editar",
            "Conta  →  Access: Apps and Policies →  Editar   (só com [route.access])",
            "Zona   →  DNS                       →  Editar",
            "Zona   →  Zona                      →  Ler",
        ] {
            ui.label(RichText::new(line).font(theme::mono(12.5)).color(TEXT));
        }
        ui.add_space(6.0);
        if flat_button(ui, "↗ ABRIR API TOKENS NA CLOUDFLARE", Tone::Plain).clicked() {
            let _ = open::that_detached("https://dash.cloudflare.com/profile/api-tokens");
        }
        ui.add_space(16.0);
        caption(ui, "2 · COLE O TOKEN");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.cf_token)
                    .password(!self.cf_show)
                    .font(theme::mono(13.0))
                    .hint_text("clique e cole com Ctrl+V")
                    .desired_width(420.0),
            );
            let toggle = if self.cf_show { "ESCONDER" } else { "MOSTRAR" };
            if flat_button(ui, toggle, Tone::Plain).clicked() {
                self.cf_show = !self.cf_show;
            }
        });
        ui.add_space(4.0);
        // O campo mascara o token; o contador mostra que algo foi colado.
        let len = self.cf_token.trim().chars().count();
        let (text, color) = match len {
            0 => ("vazio".to_owned(), TEXT_DIM),
            n => (format!("{n} caracteres colados"), AMBER),
        };
        ui.label(RichText::new(text).font(theme::mono(11.5)).color(color));
        ui.add_space(12.0);
        let ready = len > 0;
        ui.add_enabled_ui(ready, |ui| {
            if flat_button(ui, "CONECTAR", Tone::Amber).clicked() {
                let token = std::mem::take(&mut self.cf_token);
                self.cf_show = false;
                self.submit(Job::CloudflareLogin(Secret(token.trim().to_owned())));
            }
        });
    }

    /// As zonas do token, uma por linha; clicar escolhe o domínio.
    fn zone_picker(&mut self, ui: &mut Ui) {
        let (zones, error, domain, busy) = {
            let s = self.shell.backend.state();
            (
                s.zones.clone(),
                s.zones_error.clone(),
                s.domain.clone(),
                s.busy.is_some(),
            )
        };
        let time = ui.input(|i| i.time);
        let count = zones
            .as_ref()
            .map_or(String::new(), |z| format!(" · {:02}", z.len()));
        caption(ui, &format!("DOMÍNIO · ZONAS QUE O TOKEN ENXERGA{count}"));
        ui.add_space(6.0);

        let Some(zones) = zones else {
            // No snapshot nada de API: só pinta o que foi fingido.
            if !self.zones_requested && self.snapshot.is_none() {
                self.zones_requested = true;
                self.submit(Job::LoadZones);
            }
            ui.horizontal(|ui| {
                led_dot(ui, AMBER, true, time);
                ui.label(RichText::new("lendo zonas…").color(TEXT_DIM));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
            return;
        };

        if zones.is_empty() {
            alarm(
                ui,
                "NENHUMA ZONA",
                error
                    .as_deref()
                    .unwrap_or(srv_local::cloudflare::NO_ZONES_HELP),
            );
            return;
        }

        let chosen = domain
            .as_deref()
            .and_then(|d| srv_local::cloudflare::zone_for(d, &zones))
            .map(|z| z.id.clone());
        let mut pick = None;
        for (i, zone) in zones.iter().enumerate() {
            let is_chosen = chosen.as_deref() == Some(zone.id.as_str());
            let response = zone_row(ui, i + 1, zone, is_chosen, domain.as_deref(), time);
            if response.clicked() && !is_chosen && !busy {
                pick = Some(zone.name.clone());
            }
        }
        if let Some(name) = pick {
            self.submit(Job::SetDomain(name));
        }

        ui.add_space(10.0);
        match (&domain, &chosen) {
            (None, _) => {
                ui.horizontal_wrapped(|ui| {
                    led_dot(ui, RED, true, time);
                    ui.label(
                        RichText::new("SEM DOMÍNIO")
                            .font(theme::strong(12.0))
                            .color(RED),
                    );
                    ui.label(
                        RichText::new(
                            "o túnel não sobe e nada é publicado. Clique numa zona para usar.",
                        )
                        .color(TEXT_DIM),
                    );
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(120));
            }
            (Some(d), None) => {
                ui.label(
                    RichText::new(format!(
                        "{d} não está em nenhuma zona deste token: a sincronização vai falhar. \
                         Escolha uma zona acima."
                    ))
                    .color(RED),
                );
            }
            (Some(_), Some(_)) => {
                ui.label(
                    RichText::new(
                        "Trocar de zona recria rotas e DNS no domínio novo e apaga os \
                         registros antigos que o srv-local criou.",
                    )
                    .font(theme::mono(11.5))
                    .color(TEXT_DIM),
                );
            }
        }
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("erro · {err}")).color(RED));
        }
    }

    fn form_spec(&self) -> Result<NewInstance, String> {
        let f = &self.form;
        let port = match f.port.trim() {
            "" => None,
            p => Some(
                p.parse::<u16>()
                    .map_err(|_| format!("porta inválida: {p}"))?,
            ),
        };
        let subdomain = Some(f.subdomain.trim().to_owned()).filter(|s| !s.is_empty());
        let spec = NewInstance {
            name: f.name.trim().to_owned(),
            description: f.description.trim().to_owned(),
            image: f.image.trim().to_owned(),
            port,
            subdomain,
            enabled: f.enabled,
        };
        spec.validate().map_err(|e| format!("{e:#}"))?;
        Ok(spec)
    }
}

// ---------------------------------------------------------------- peças

#[derive(Clone, Copy)]
enum Tone {
    Amber,
    Plain,
    Red,
}

/// Botão retangular de 1 px; âmbar e vermelho para ação principal e perigo.
fn flat_button(ui: &mut Ui, label: &str, tone: Tone) -> egui::Response {
    let color = match tone {
        Tone::Amber => AMBER,
        Tone::Plain => TEXT,
        Tone::Red => RED,
    };
    let border = match tone {
        Tone::Amber => AMBER_DIM,
        Tone::Plain => LINE,
        Tone::Red => RED,
    };
    ui.add(
        egui::Button::new(RichText::new(label).font(theme::strong(11.5)).color(color))
            .fill(BG)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(0.0),
    )
}

/// Bloco de alarme: LED vermelho, título e a explicação.
fn alarm(ui: &mut Ui, title: &str, text: &str) {
    // A moldura ocupa a largura do conteúdo: limita antes de abrir.
    let width = (ui.available_width() - 26.0).min(560.0);
    egui::Frame::new()
        .stroke(Stroke::new(1.0, RED))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                led_dot(ui, RED, false, 0.0);
                ui.label(RichText::new(title).font(theme::strong(12.5)).color(RED));
            });
            ui.label(RichText::new(text).font(theme::mono(12.0)).color(TEXT));
        });
}

/// Nome da situação da zona no painel; `active` não aparece.
fn zone_status(status: &str) -> Option<String> {
    match status {
        "active" => None,
        "pending" => Some("PENDENTE".into()),
        "initializing" => Some("INICIANDO".into()),
        "moved" => Some("MOVIDA".into()),
        "deleted" => Some("APAGADA".into()),
        "read only" => Some("SÓ LEITURA".into()),
        other => Some(other.to_uppercase()),
    }
}

/// Uma zona: `Z01 ● exemplo.com ……… EM USO`. Âmbar aceso na escolhida.
fn zone_row(
    ui: &mut Ui,
    unit: usize,
    zone: &srv_local::cloudflare::Zone,
    chosen: bool,
    domain: Option<&str>,
    time: f64,
) -> egui::Response {
    let width = ui.available_width().min(560.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), Sense::click());
    let hovered = response.hovered() && !chosen;
    let p = ui.painter();
    if chosen || hovered {
        p.rect_filled(rect, 0.0, RAISED);
    }
    if chosen {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            0.0,
            AMBER,
        );
    }
    p.hline(
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, LINE),
    );
    let left = rect.left() + 14.0;
    let mid = rect.center().y;
    p.text(
        egui::pos2(left, mid),
        egui::Align2::LEFT_CENTER,
        format!("Z{unit:02}"),
        theme::mono(11.0),
        TEXT_DIM,
    );
    paint_led(
        ui,
        egui::pos2(left + 42.0, mid),
        if chosen { AMBER } else { TEXT_DIM },
        false,
        time,
    );
    let p = ui.painter();
    let name = p.text(
        egui::pos2(left + 60.0, mid),
        egui::Align2::LEFT_CENTER,
        &zone.name,
        theme::strong(13.5),
        if chosen { AMBER } else { TEXT },
    );
    // Subdomínio da zona em uso: mostra o domínio inteiro ao lado.
    if chosen && let Some(d) = domain.filter(|d| !d.eq_ignore_ascii_case(&zone.name)) {
        p.text(
            egui::pos2(name.right() + 10.0, mid),
            egui::Align2::LEFT_CENTER,
            format!("→ {d}"),
            theme::mono(11.5),
            TEXT_DIM,
        );
    }
    let right = rect.right() - 12.0;
    let status = zone_status(&zone.status);
    let mut x = right;
    if let Some(status) = &status {
        let r = p.text(
            egui::pos2(x, mid),
            egui::Align2::RIGHT_CENTER,
            status,
            theme::strong(11.0),
            RED,
        );
        x = r.left() - 12.0;
    }
    let tag = if chosen {
        Some(("EM USO", AMBER))
    } else if hovered {
        Some(("USAR", AMBER_DIM))
    } else {
        None
    };
    if let Some((tag, color)) = tag {
        p.text(
            egui::pos2(x, mid),
            egui::Align2::RIGHT_CENTER,
            tag,
            theme::strong(11.0),
            color,
        );
    }
    if hovered {
        p.rect_stroke(
            rect.shrink(0.5),
            0.0,
            Stroke::new(1.0, AMBER_DIM),
            StrokeKind::Inside,
        );
    }
    let response = if status.is_some() {
        response.on_hover_text("Zona ainda não ativa: o DNS só responde quando ela ativar.")
    } else {
        response
    };
    if chosen {
        response
    } else {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

fn access_summary(access: &RouteAccess) -> String {
    let mut who: Vec<String> = access.emails.clone();
    who.extend(access.domains.iter().map(|d| format!("@{d}")));
    who.extend(access.groups.iter().map(|g| format!("grupo {g}")));
    format!(
        "Cloudflare Access · {} · sessão {}",
        who.join(", "),
        access.session_duration()
    )
}

fn hook_text(hook: &Hook) -> String {
    match hook {
        Hook::Command(cmd) => cmd.clone(),
        Hook::Detailed(detail) => detail.run.clone(),
    }
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::strong(10.5))
            .color(TEXT_DIM),
    );
}

fn kv(ui: &mut Ui, k: &str, v: &str) {
    caption(ui, k);
    ui.label(RichText::new(v).font(theme::strong(12.5)).color(TEXT));
}

fn field(ui: &mut Ui, value: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(320.0),
    );
}

fn rule(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let y = rect.top();
    ui.painter()
        .hline(rect.left()..=rect.right(), y, Stroke::new(1.0, LINE));
    ui.add_space(1.0);
}

fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 18.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, LINE);
    ui.add_space(6.0);
}

/// LED redondo; piscando, alterna entre aceso e apagado.
fn led_dot(ui: &mut Ui, color: Color32, blink: bool, time: f64) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
    paint_led(ui, rect.center(), color, blink, time);
}

fn paint_led(ui: &Ui, center: egui::Pos2, color: Color32, blink: bool, time: f64) {
    let lit = !blink || (time * 2.5).sin() > -0.2;
    let p = ui.painter();
    if lit && color != TEXT_DIM {
        // Halo do fósforo.
        p.circle_filled(center, 8.0, color.gamma_multiply(0.18));
        p.circle_filled(center, 4.5, color);
    } else {
        p.circle_stroke(center, 4.0, Stroke::new(1.0, TEXT_DIM));
    }
}

fn health_style(h: Health) -> (Color32, &'static str) {
    match h {
        Health::Up => (AMBER, "NO AR"),
        Health::Starting => (AMBER, "SUBINDO"),
        Health::Degraded => (RED, "PROBLEMA"),
        Health::Down => (TEXT_DIM, "PARADA"),
        Health::Unknown => (TEXT_DIM, "SEM DOCKER"),
    }
}

/// Uma unidade do rack: `U01 ● nome / rota ………… ESTADO 2/2 BOOT`.
fn rack_row(
    ui: &mut Ui,
    unit: usize,
    st: &Status,
    selected: bool,
    domain: Option<&str>,
    time: f64,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 52.0), Sense::click());
    let p = ui.painter();
    let hovered = response.hovered();
    if selected || hovered {
        p.rect_filled(rect, 0.0, RAISED);
    }
    if selected {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            0.0,
            AMBER,
        );
    }
    p.hline(
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, LINE),
    );

    let mf = &st.instance.manifest;
    let left = rect.left() + 16.0;
    let mid = rect.center().y;
    p.text(
        egui::pos2(left, mid),
        egui::Align2::LEFT_CENTER,
        format!("U{unit:02}"),
        theme::mono(11.0),
        TEXT_DIM,
    );
    let (color, label) = health_style(st.health);
    let led_color = if st.health == Health::Down && !mf.enabled {
        TEXT_DIM
    } else {
        color
    };
    paint_led(
        ui,
        egui::pos2(left + 44.0, mid),
        led_color,
        st.health == Health::Starting,
        time,
    );
    let p = ui.painter();
    let name_color = if mf.enabled { TEXT } else { TEXT_DIM };
    p.text(
        egui::pos2(left + 62.0, mid - 8.0),
        egui::Align2::LEFT_CENTER,
        &st.instance.name,
        theme::strong(13.5),
        name_color,
    );
    let sub = match (&mf.route, st.instance.is_gateway(), domain) {
        (Some(r), _, _) => format!("{} → {}", r.subdomain, r.upstream),
        (None, true, Some(d)) => format!("*.{d}"),
        (None, true, None) => "sem domínio · túnel parado".into(),
        _ => "interna".into(),
    };
    p.text(
        egui::pos2(left + 62.0, mid + 9.0),
        egui::Align2::LEFT_CENTER,
        sub,
        theme::mono(11.0),
        TEXT_DIM,
    );

    let right = rect.right() - 14.0;
    p.text(
        egui::pos2(right, mid - 8.0),
        egui::Align2::RIGHT_CENTER,
        label,
        theme::strong(11.5),
        color,
    );
    let running = st.containers.iter().filter(|c| c.is_running()).count();
    let boot = if mf.enabled { "BOOT" } else { "MANUAL" };
    p.text(
        egui::pos2(right, mid + 9.0),
        egui::Align2::RIGHT_CENTER,
        format!("{running}/{} · {boot}", st.containers.len()),
        theme::mono(10.5),
        if mf.enabled { AMBER_DIM } else { TEXT_DIM },
    );
    if hovered {
        p.rect_stroke(
            rect.shrink(0.5),
            0.0,
            Stroke::new(1.0, AMBER_DIM),
            StrokeKind::Inside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
