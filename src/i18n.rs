//! User interface translations (English, Bulgarian).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Bg,
}

impl Lang {
    /// Parse a language code such as "bg", "bg_BG", "en-US". Unknown codes give None.
    pub fn from_code(code: &str) -> Option<Lang> {
        let c = code.trim().to_ascii_lowercase();
        if c.starts_with("bg") || c.starts_with("bul") {
            Some(Lang::Bg)
        } else if c.starts_with("en") {
            Some(Lang::En)
        } else {
            None
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Bg => "bg",
        }
    }
}

pub struct Tr {
    pub comics: &'static str,
    pub exit: &'static str,
    pub no_comics: &'static str,
    pub put_files: &'static str,
    pub prev: &'static str,
    pub next: &'static str,
    pub new_book: &'static str,
    pub finished: &'static str,
    pub cannot_open: &'static str,
    pub cannot_show: &'static str,
    pub panel_zoom: &'static str,
    pub page_first: &'static str,
    pub fade: &'static str,
    pub color_boost: &'static str,
    pub crop: &'static str,
    pub flash_never: &'static str,
    pub flash_every: &'static str,
    pub library: &'static str,
    pub refresh: &'static str,
    pub close: &'static str,
    pub language: &'static str,
    page: &'static str,
    of: &'static str,
}

static EN: Tr = Tr {
    comics: "Comics",
    exit: "Exit",
    no_comics: "No comics found",
    put_files: "Put .epub or .cbz comic files anywhere under:",
    prev: "‹ Prev",
    next: "Next ›",
    new_book: "New",
    finished: "Finished",
    cannot_open: "Cannot open:",
    cannot_show: "Cannot show page",
    panel_zoom: "Panel zoom",
    page_first: "Page first",
    fade: "Fade around",
    color_boost: "Colour boost",
    crop: "Crop margins",
    flash_never: "Flash: never",
    flash_every: "Flash: every",
    library: "Library",
    refresh: "Refresh",
    close: "Close",
    language: "Lang: EN",
    page: "Page",
    of: "of",
};

static BG: Tr = Tr {
    comics: "Комикси",
    exit: "Изход",
    no_comics: "Няма намерени комикси",
    put_files: "Сложете комикси (.epub или .cbz) някъде в:",
    prev: "‹ Назад",
    next: "Напред ›",
    new_book: "Нова",
    finished: "Прочетена",
    cannot_open: "Не може да се отвори:",
    cannot_show: "Не може да се покаже страница",
    panel_zoom: "Кадър по кадър",
    page_first: "Първо страницата",
    fade: "Избледни фона",
    color_boost: "Ярки цветове",
    crop: "Изрежи полетата",
    flash_never: "Опресняване: не",
    flash_every: "Опресняване:",
    library: "Библиотека",
    refresh: "Опресни",
    close: "Затвори",
    language: "Език: БГ",
    page: "Стр.",
    of: "от",
};

impl Tr {
    pub fn get(lang: Lang) -> &'static Tr {
        match lang {
            Lang::En => &EN,
            Lang::Bg => &BG,
        }
    }
    /// "12 books" / "12 книги"
    pub fn books(&self, n: usize) -> String {
        if std::ptr::eq(self, &BG) {
            format!("{n} {}", if n == 1 { "книга" } else { "книги" })
        } else {
            format!("{n} {}", if n == 1 { "book" } else { "books" })
        }
    }
    /// "Page 3 / 120"
    pub fn page_slash(&self, p: usize, total: usize) -> String {
        format!("{} {p} / {total}", self.page)
    }
    /// "Page 3 of 120"
    pub fn page_of(&self, p: usize, total: usize) -> String {
        format!("{} {p} {} {total}", self.page, self.of)
    }
}
