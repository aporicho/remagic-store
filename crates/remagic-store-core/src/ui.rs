use crate::{AppIdV1, AppStatusV1, PackageProgressV1, StoreError, StoreStateV1};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "screen", rename_all = "snake_case")]
pub enum StoreScreenV1 {
    Catalog,
    Detail { app_id: AppIdV1 },
    Progress { app_id: AppIdV1 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PrimaryActionV1 {
    OpenDetails { app_id: AppIdV1 },
    Install { app_id: AppIdV1 },
    Upgrade { app_id: AppIdV1 },
    Configure { app_id: AppIdV1 },
    Open { app_id: AppIdV1 },
    Retry { app_id: AppIdV1 },
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressBarV1 {
    pub label: String,
    pub completed: u64,
    pub total: u64,
    pub fraction: Option<f32>,
}

impl From<&PackageProgressV1> for ProgressBarV1 {
    fn from(progress: &PackageProgressV1) -> Self {
        Self {
            label: progress.phase.display_name().into(),
            completed: progress.completed,
            total: progress.total,
            fraction: progress.fraction(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoreCardV1 {
    pub app_id: AppIdV1,
    pub name: String,
    pub summary: String,
    pub version: String,
    pub status_label: String,
    pub enabled: bool,
    pub action: PrimaryActionV1,
    #[serde(default)]
    pub progress: Option<ProgressBarV1>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StorePageV1 {
    pub title: String,
    pub subtitle: String,
    pub screen: StoreScreenV1,
    pub cards: Vec<StoreCardV1>,
}

pub struct StoreUiV1;

impl StoreUiV1 {
    pub fn build(state: &StoreStateV1, screen: StoreScreenV1) -> Result<StorePageV1, StoreError> {
        state.validate()?;
        let cards = match &screen {
            StoreScreenV1::Catalog => state.apps.iter().map(card_for_catalog).collect(),
            StoreScreenV1::Detail { app_id } | StoreScreenV1::Progress { app_id } => {
                let app = state
                    .app(app_id)
                    .ok_or_else(|| StoreError::UnknownApp(app_id.to_string()))?;
                vec![card_for_detail(app)]
            }
        };
        let subtitle = match &screen {
            StoreScreenV1::Catalog => "ReMagic 第一方应用".into(),
            StoreScreenV1::Detail { .. } => "应用详情".into(),
            StoreScreenV1::Progress { .. } => "请保持设备连接".into(),
        };
        Ok(StorePageV1 {
            title: "应用商店".into(),
            subtitle,
            screen,
            cards,
        })
    }

    pub fn render_text(page: &StorePageV1) -> String {
        let mut output = format!("{}\n{}\n", page.title, page.subtitle);
        for card in &page.cards {
            output.push_str(&format!(
                "\n{}  {}\n{}\n{}\n",
                card.name, card.version, card.summary, card.status_label
            ));
            if let Some(progress) = &card.progress {
                let value = progress
                    .fraction
                    .map(|fraction| format!(" {:.0}%", fraction * 100.0))
                    .unwrap_or_default();
                output.push_str(&format!("{}{}\n", progress.label, value));
            }
        }
        output
    }
}

fn card_for_catalog(app: &crate::StoreAppStateV1) -> StoreCardV1 {
    let mut card = card_for_detail(app);
    card.enabled = true;
    card.action = PrimaryActionV1::OpenDetails {
        app_id: app.id.clone(),
    };
    card
}

fn card_for_detail(app: &crate::StoreAppStateV1) -> StoreCardV1 {
    let (status_label, enabled, action) =
        action_for_status(&app.id, &app.status, app.progress.is_some());
    StoreCardV1 {
        app_id: app.id.clone(),
        name: app.name.clone(),
        summary: app.summary.clone(),
        version: app.available_version.to_string(),
        status_label,
        enabled,
        action,
        progress: app.progress.as_ref().map(ProgressBarV1::from),
    }
}

fn action_for_status(
    id: &AppIdV1,
    status: &AppStatusV1,
    busy: bool,
) -> (String, bool, PrimaryActionV1) {
    if busy {
        return ("处理中".into(), false, PrimaryActionV1::None);
    }
    match status {
        AppStatusV1::NotInstalled => (
            "未安装".into(),
            true,
            PrimaryActionV1::Install { app_id: id.clone() },
        ),
        AppStatusV1::Installed { .. } => (
            "已安装".into(),
            true,
            PrimaryActionV1::Open { app_id: id.clone() },
        ),
        AppStatusV1::NeedsConfiguration { .. } => (
            "需要配置".into(),
            true,
            PrimaryActionV1::Configure { app_id: id.clone() },
        ),
        AppStatusV1::UpdateAvailable { .. } => (
            "有更新".into(),
            true,
            PrimaryActionV1::Upgrade { app_id: id.clone() },
        ),
        AppStatusV1::Incompatible { .. } => {
            ("与当前设备不兼容".into(), false, PrimaryActionV1::None)
        }
        AppStatusV1::Failed { retryable, .. } if *retryable => (
            "安装失败".into(),
            true,
            PrimaryActionV1::Retry { app_id: id.clone() },
        ),
        AppStatusV1::Failed { .. } => ("安装失败".into(), false, PrimaryActionV1::None),
    }
}
