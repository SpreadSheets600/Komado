use super::*;

impl Party {
    pub(super) fn say(&self, text: String) {
        let mut state = self.state.lock().unwrap();
        state.told += 1;
        state.news.push_back(text);
        if state.news.len() > 8 {
            state.news.pop_front();
        }
        drop(state);
        self.changed();
    }

    pub fn news(&self, seen: &mut usize) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let new = (state.told - (*seen).min(state.told)).min(state.news.len());
        *seen = state.told;
        state.news.iter().skip(state.news.len() - new).cloned().collect()
    }

    pub fn write(&self, line: Line) {
        let line = match line {
            Line::Text(text) => Line::Text(text.trim().chars().take(LONGEST_LINE).collect()),
            sign => sign,
        };
        if !line.is_sane() {
            return;
        }
        if self.hosts {
            return self.pass_on(HOST, line);
        }
        self.keep(self.me(), line.clone());
        self.ask(Up::Say(line));
    }

    pub(super) fn pass_on(&self, from: u8, line: Line) {
        if !line.is_sane() {
            return;
        }
        let state = self.state.lock().unwrap();
        for (id, guest) in &state.guests {
            if *id != from {
                guest.down.send(Down::Said { from, line: line.clone() }).ok();
            }
        }
        drop(state);
        self.keep(from, line);
    }

    pub(super) fn keep(&self, from: u8, line: Line) {
        let mut state = self.state.lock().unwrap();
        state.lines += 1;
        let number = state.lines;
        state.chat.push_back(Said { number, from, line, at: Instant::now() });
        if state.chat.len() > LINES {
            state.chat.pop_front();
        }
        drop(state);
        self.changed();
    }

    pub fn chat(&self, after: usize) -> Vec<Said> {
        let state = self.state.lock().unwrap();
        state.chat.iter().filter(|said| said.number > after).cloned().collect()
    }

    pub fn lines(&self) -> usize {
        self.state.lock().unwrap().lines
    }
}
