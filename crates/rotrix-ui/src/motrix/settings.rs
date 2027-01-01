//! The settings route: the grid of category cards the original shows.
//!
//! Markup, copy and the per-card border rules come from
//! `src/renderer/routes/settings/{settings-page,card-registry}.tsx`; the class
//! strings are the ones `scripts/ui-port/extract.py` read out of the capture.

use super::{classes, panel, t};
use crate::ViewData;
use leptos::prelude::*;

/// One card: `name` is both the artwork name and the `alt` text.
struct Card {
    name: &'static str,
    icon: &'static str,
    /// Border rules; the last row drops its bottom rule at wider widths.
    class: &'static str,
}

const CARDS: [Card; 8] = [
    Card {
        name: "general",
        icon: "general",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "appearance",
        icon: "appearance",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "downloads",
        icon: "download",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "bittorrent",
        icon: "bittorrent",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "integration",
        icon: "integration",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "network",
        icon: "network",
        class: classes::SETTINGS_GRID_SETTINGS_CARD,
    },
    Card {
        name: "advanced",
        icon: "advanced",
        class: classes::SETTINGS_GRID_SETTINGS_CARD__2,
    },
    Card {
        name: "about",
        icon: "about",
        class: classes::SETTINGS_GRID_SETTINGS_CARD__3,
    },
];

/// The description the original shows for General in a browser build.
const GENERAL_DESC_KEY: &str = "settings.general.inAppNotificationsDesc";

fn card(data: &ViewData, card: &'static Card) -> impl IntoView + use<> {
    let label_key = format!("settings.cards.{}.title", card.name);
    // The browser build points General at the notifications copy, which is the
    // sentence this build shows too.
    let desc_key = if card.name == "general" {
        GENERAL_DESC_KEY.to_string()
    } else {
        format!("settings.cards.{}.desc", card.name)
    };
    let alt = card.name.to_string();
    let src = format!("/assets/motrix/icon-{}@1x.webp", card.icon);
    let srcset = format!(
        "/assets/motrix/icon-{}@1x.webp 1x, /assets/motrix/icon-{}@2x.webp 2x",
        card.icon, card.icon
    );
    view! {
        <button type="button" data-slot="settings-card" class=card.class>
            <div class=classes::SETTINGS_CARD_DIV>
                <img
                    width="52"
                    height="52"
                    class=classes::SETTINGS_CARD_IMG
                    alt=alt
                    draggable="false"
                    srcset=srcset
                    src=src
                />
            </div>
            <div class=classes::SETTINGS_CARD_DIV__2>
                <div class=classes::SETTINGS_CARD_DIV__3>{t(data, &label_key, card.name)}</div>
                <div class=classes::SETTINGS_CARD_DIV__4>{t(data, &desc_key, "")}</div>
            </div>
        </button>
    }
}

pub fn page(data: &ViewData) -> impl IntoView + use<> {
    let body = view! {
        <div class=classes::SIDEBAR_INSET_DIV__22>
            <div data-slot="settings-grid" class=classes::SIDEBAR_INSET_SETTINGS_GRID>
                {CARDS.iter().map(|card| self::card(data, card)).collect_view()}
            </div>
        </div>
    }
    .into_any();
    panel(
        data,
        t(data, "settings.title", "Settings"),
        ().into_any(),
        body,
    )
}
