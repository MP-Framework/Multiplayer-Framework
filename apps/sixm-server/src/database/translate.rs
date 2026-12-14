//! MySQL spelling compatibility only. SQLite still prepares and authorizes every
//! statement. The caller executes generated indexes in the same transaction.
type ResultOf<T> = Result<T, String>;

fn at(tokens: &[&str], position: usize, words: &[&str]) -> bool {
    tokens
        .get(position..position + words.len())
        .is_some_and(|part| {
            part.iter()
                .zip(words)
                .all(|(token, word)| token.eq_ignore_ascii_case(word))
        })
}

fn lex(sql: &str) -> ResultOf<Vec<&str>> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    let mut depth = 0usize;
    while index < bytes.len() {
        let start = index;
        let byte = bytes[index];
        index += 1;
        match byte {
            c if c.is_ascii_whitespace() => continue,
            b'#' | b'-' if byte == b'#' || bytes.get(index) == Some(&b'-') => {
                if byte == b'-'
                    && bytes
                        .get(index + 1)
                        .is_some_and(|c| !c.is_ascii_whitespace())
                {
                    return Err("separate subtraction signs with spaces".into());
                }
                while index < bytes.len() && !matches!(bytes[index], b'\n' | b'\r') {
                    index += 1;
                }
                continue;
            }
            b'/' if bytes.get(index) == Some(&b'*') => {
                if bytes.get(index + 1) == Some(&b'!') {
                    return Err("expand version comments first".into());
                }
                index += 1;
                index += sql[index..].find("*/").ok_or("close the comment")? + 2;
                continue;
            }
            b'\'' | b'"' | 96 => loop {
                let current = *bytes.get(index).ok_or("close the quoted value")?;
                index += 1;
                if current == b'\\' && byte != 96 {
                    return Err("bind backslash strings as values".into());
                }
                if current == byte {
                    if bytes.get(index) != Some(&byte) {
                        break;
                    }
                    index += 1;
                }
            },
            b'(' => {
                depth += 1;
                if depth > 64 {
                    return Err("reduce nesting".into());
                }
            }
            b')' => depth = depth.checked_sub(1).ok_or("unmatched parenthesis")?,
            b';' => {
                if depth != 0 {
                    return Err("one statement per call".into());
                }
            }
            b'0'..=b'9' | b'.'
                if byte != b'.' || bytes.get(index).is_some_and(u8::is_ascii_digit) =>
            {
                while bytes
                    .get(index)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
                {
                    index += 1;
                }
                if matches!(bytes.get(index), Some(b'e' | b'E')) {
                    index += 1;
                    if matches!(bytes.get(index), Some(b'+' | b'-')) {
                        index += 1;
                    }
                    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                        index += 1;
                    }
                }
            }
            b'@' | b':' | b'$' | b'?' | b'_' | b'a'..=b'z' | b'A'..=b'Z' | 128..=255 => {
                while bytes.get(index).is_some_and(|b| {
                    b.is_ascii_alphanumeric() || *b >= 128 || matches!(*b, b'_' | b'$')
                }) {
                    index += 1;
                }
            }
            _ => {
                for operator in [
                    "<=>", "->>", "->", "<=", ">=", "!=", "<>", "<<", ">>", "||", "&&", ":=",
                ] {
                    if sql[start..].starts_with(operator) {
                        if matches!(operator, "<=>" | "||" | "&&" | ":=") {
                            return Err("use IS, OR, AND or explicit assignment".into());
                        }
                        index = start + operator.len();
                        break;
                    }
                }
            }
        }
        if tokens.last() == Some(&";") {
            return Err("one statement per call".into());
        }
        tokens.push(&sql[start..index]);
    }
    if tokens.last() == Some(&";") {
        tokens.pop();
    }
    if tokens.is_empty() || depth != 0 {
        return Err("provide one balanced statement".into());
    }
    Ok(tokens)
}

fn close(tokens: &[&str], start: usize) -> ResultOf<usize> {
    if !at(tokens, start, &["("]) {
        return Err("expected parenthesized list".into());
    }
    let mut depth = 0;
    for (position, token) in tokens.iter().enumerate().skip(start) {
        match *token {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return Ok(position);
                }
            }
            _ => {}
        }
    }
    Err("unclosed list".into())
}

fn parts<'a>(tokens: &'a [&'a str]) -> ResultOf<Vec<&'a [&'a str]>> {
    let mut items = Vec::new();
    let mut start = 0;
    let mut position = 0;
    while position < tokens.len() {
        match tokens[position] {
            "(" => position = close(tokens, position)?,
            "," => {
                items.push(&tokens[start..position]);
                start = position + 1;
            }
            _ => {}
        }
        position += 1;
    }
    items.push(&tokens[start..]);
    if items.iter().any(|item| item.is_empty()) {
        return Err("empty list item".into());
    }
    Ok(items)
}

fn identifier(token: &str) -> ResultOf<&str> {
    let name = token
        .strip_prefix(char::from(96))
        .and_then(|s| s.strip_suffix(char::from(96)))
        .unwrap_or(token);
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("use a simple identifier".into());
    }
    Ok(name)
}

fn expression(tokens: &[&str], mut upsert: bool) -> ResultOf<String> {
    let mut output = Vec::new();
    let mut position = 0;
    while position < tokens.len() {
        let word = tokens[position].to_ascii_uppercase();
        if at(tokens, position, &["ON", "DUPLICATE", "KEY", "UPDATE"]) {
            output.push("ON CONFLICT DO UPDATE SET".to_string());
            upsert = true;
            position += 4;
            continue;
        }
        if position == 0 && at(tokens, 0, &["INSERT", "IGNORE", "INTO"]) {
            output.push("INSERT OR IGNORE INTO".into());
            position += 3;
            continue;
        }
        if at(tokens, position + 1, &["("])
            && (matches!(
                word.as_str(),
                "NOW"
                    | "CURRENT_TIMESTAMP"
                    | "UNIX_TIMESTAMP"
                    | "DATE_ADD"
                    | "DATE_SUB"
                    | "RAND"
                    | "CONCAT"
                    | "IF"
            ) || (upsert && word == "VALUES"))
        {
            let end = close(tokens, position + 1)?;
            let body = &tokens[position + 2..end];
            let replacement = match word.as_str() {
                "NOW" | "CURRENT_TIMESTAMP" if body.is_empty() => "CURRENT_TIMESTAMP".into(),
                "UNIX_TIMESTAMP" => format!("unixepoch({})", expression(body, upsert)?),
                "RAND" if body.is_empty() => {
                    "((random() & 9007199254740991) / 9007199254740992.0)".into()
                }
                "IF" => format!("iif({})", expression(body, upsert)?),
                "VALUES" if body.len() == 1 => format!("excluded.{}", body[0]),
                "CONCAT" => {
                    // SQLite concat() skips NULL, MySQL propagates it.
                    let args = parts(body)?
                        .into_iter()
                        .map(|item| expression(item, upsert))
                        .collect::<ResultOf<Vec<_>>>()?;
                    format!("(CAST(({}) AS TEXT))", args.join(") || ("))
                }
                "DATE_ADD" | "DATE_SUB" => {
                    let args = parts(body)?;
                    if args.len() != 2 || args[1].len() != 3 || !at(args[1], 0, &["INTERVAL"]) {
                        return Err("use datetime(value, modifier)".into());
                    }
                    let unit = args[1][2].to_ascii_lowercase();
                    if !matches!(
                        unit.as_str(),
                        "second" | "minute" | "hour" | "day" | "month" | "year"
                    ) {
                        return Err("use a supported datetime modifier".into());
                    }
                    let sign = if word == "DATE_SUB" { "-" } else { "" };
                    let floor = if matches!(unit.as_str(), "month" | "year") {
                        ", 'floor'"
                    } else {
                        ""
                    };
                    format!(
                        "datetime({}, ({}({})) || ' {}'{})",
                        expression(args[0], upsert)?,
                        sign,
                        args[1][1],
                        unit,
                        floor
                    )
                }
                _ => return Err("use SQLite timestamp or random functions".into()),
            };
            output.push(replacement);
            position = end + 1;
        } else {
            output.push(tokens[position].to_string());
            position += 1;
        }
    }
    Ok(output.join(" "))
}

fn column(tokens: &[&str]) -> ResultOf<String> {
    let name = tokens[0];
    let kind = tokens
        .get(1)
        .ok_or("give the column a type")?
        .to_ascii_uppercase();
    let mut position = 2;
    let options = if at(tokens, position, &["("]) {
        let end = close(tokens, position)?;
        let options = &tokens[position + 1..end];
        position = end + 1;
        options
    } else {
        &tokens[0..0]
    };
    let mut definition = match kind.as_str() {
        "INT" | "INTEGER" | "BIGINT" | "SMALLINT" | "MEDIUMINT" | "TINYINT" => {
            "INTEGER".to_string()
        }
        "VARCHAR" | "CHAR" | "TEXT" | "LONGTEXT" | "MEDIUMTEXT" | "TINYTEXT" | "DATETIME"
        | "TIMESTAMP" | "DATE" | "JSON" => "TEXT COLLATE NOCASE".into(),
        "ENUM" => {
            if !parts(options)?
                .iter()
                .all(|item| item.len() == 1 && item[0].starts_with('\''))
            {
                return Err("use ENUM with literal choices".into());
            }
            format!(
                "TEXT COLLATE NOCASE CHECK ({name} IN ({}))",
                options.join(" ")
            )
        }
        "DECIMAL" | "NUMERIC" => "NUMERIC".into(),
        "FLOAT" | "DOUBLE" | "REAL" => "REAL".into(),
        "BOOL" | "BOOLEAN" => "INTEGER".into(),
        _ => return Err("use INTEGER, TEXT, REAL or NUMERIC".into()),
    };
    if kind != "ENUM"
        && options
            .iter()
            .any(|word| *word != "," && word.parse::<u32>().is_err())
    {
        return Err("use a numeric column width".into());
    }
    let mut extra = Vec::new();
    let mut automatic = false;
    let mut primary = false;
    while position < tokens.len() {
        let word = tokens[position].to_ascii_uppercase();
        match word.as_str() {
            "UNSIGNED" if matches!(definition.as_str(), "INTEGER" | "NUMERIC" | "REAL") => {
                definition.push_str(&format!(" CHECK ({name} >= 0)"))
            }
            "AUTO_INCREMENT" => automatic = true,
            "PRIMARY" if at(tokens, position, &["PRIMARY", "KEY"]) => {
                primary = true;
                position += 1;
            }
            "COMMENT"
                if tokens
                    .get(position + 1)
                    .is_some_and(|s| s.starts_with('\'')) =>
            {
                position += 1
            }
            "COLLATE" | "CHARSET" | "CHARACTER" => {
                if word == "CHARACTER" && at(tokens, position + 1, &["SET"]) {
                    position += 1;
                }
                if at(tokens, position + 1, &["="]) {
                    position += 1;
                }
                let option = tokens
                    .get(position + 1)
                    .ok_or("missing collation")?
                    .to_ascii_lowercase();
                if option == "binary" || option.ends_with("_bin") {
                    definition = definition.replace("COLLATE NOCASE", "COLLATE BINARY");
                } else if option != "nocase"
                    && !option.ends_with("_ci")
                    && !matches!(option.as_str(), "utf8" | "utf8mb4")
                {
                    return Err("use a supported UTF-8 collation".into());
                }
                position += 1;
            }
            "ON" if at(tokens, position, &["ON", "UPDATE"]) => {
                return Err("set updated time in UPDATE explicitly".into());
            }
            "(" => {
                let end = close(tokens, position)?;
                extra.extend_from_slice(&tokens[position..=end]);
                position = end;
            }
            _ => extra.push(tokens[position]),
        }
        position += 1;
    }
    if automatic && !(primary && definition.starts_with("INTEGER")) {
        return Err("use a single INTEGER PRIMARY KEY for AUTO_INCREMENT".into());
    }
    let key = if automatic {
        " PRIMARY KEY AUTOINCREMENT"
    } else if primary {
        " PRIMARY KEY"
    } else {
        ""
    };
    Ok(format!(
        "{name} {definition}{key} {}",
        expression(&extra, false)?
    ))
}

fn index_name(table: &str, key: &str) -> ResultOf<String> {
    let table = identifier(table)?;
    let key = identifier(key)?;
    Ok(format!("mysql_{}_{}_{}", table.len(), table, key))
}

fn create(tokens: &[&str]) -> ResultOf<Vec<String>> {
    let conditional = at(tokens, 2, &["IF", "NOT", "EXISTS"]);
    let position = if conditional { 5 } else { 2 };
    let table = *tokens.get(position).ok_or("missing table")?;
    let end = close(tokens, position + 1)?;
    let fields = parts(&tokens[position + 2..end])?;
    let auto: Vec<_> = fields
        .iter()
        .filter(|item| {
            item.iter()
                .any(|w| w.eq_ignore_ascii_case("AUTO_INCREMENT"))
        })
        .map(|item| item[0])
        .collect();
    if auto.len() > 1 {
        return Err("only one AUTO_INCREMENT allowed".into());
    }
    let mut definitions = Vec::new();
    let mut indexes = Vec::new();
    // Bound expansion while building the list, before the transaction-wide limit.
    let mut remaining = 1usize << 20;
    let mut merged = false;
    for field in fields {
        if at(field, 0, &["PRIMARY", "KEY"]) && !auto.is_empty() {
            if merged
                || field.len() != 5
                || !at(field, 2, &["("])
                || !identifier(field[3])?.eq_ignore_ascii_case(identifier(auto[0])?)
            {
                return Err("use one primary key on the auto column".into());
            }
            merged = true;
            continue;
        }
        let unique = usize::from(at(field, 0, &["UNIQUE"]));
        if at(field, unique, &["KEY"]) || at(field, unique, &["INDEX"]) {
            let key = field.get(unique + 1).ok_or("name the index")?;
            let key = index_name(table, key)?;
            let start = unique + 2;
            let last = close(field, start)?;
            if last + 1 != field.len()
                && !(last + 3 == field.len() && at(field, last + 1, &["USING", "BTREE"]))
            {
                return Err("use a plain index".into());
            }
            if field[start + 1..last].contains(&"(") {
                return Err("remove prefix lengths from the index".into());
            }
            let guard = if conditional { "IF NOT EXISTS " } else { "" };
            let modifier = if unique == 1 { "UNIQUE " } else { "" };
            let generated = format!(
                "CREATE {modifier}INDEX {guard}{key} ON {table} {}",
                field[start..=last].join(" ")
            );
            remaining = remaining
                .checked_sub(generated.len())
                .ok_or("split indexes into smaller calls")?;
            indexes.push(generated);
        } else if ["PRIMARY", "UNIQUE", "FOREIGN", "CONSTRAINT", "CHECK"]
            .iter()
            .any(|word| at(field, 0, &[word]))
        {
            definitions.push(expression(field, false)?);
        } else {
            let mut body = field.to_vec();
            if auto.first() == Some(&field[0])
                && !field.windows(2).any(|w| at(w, 0, &["PRIMARY", "KEY"]))
            {
                if !tokens.windows(2).any(|w| at(w, 0, &["PRIMARY", "KEY"])) {
                    return Err("declare the AUTO_INCREMENT field PRIMARY KEY".into());
                }
                body.extend(["PRIMARY", "KEY"]);
            }
            definitions.push(column(&body)?);
        }
    }
    let mut cursor = end + 1;
    while cursor < tokens.len() {
        if at(tokens, cursor, &["DEFAULT"]) {
            cursor += 1;
        }
        let option = tokens
            .get(cursor)
            .ok_or("incomplete table option")?
            .to_ascii_uppercase();
        cursor += 1;
        if option == "CHARACTER" && at(tokens, cursor, &["SET"]) {
            cursor += 1;
        }
        if at(tokens, cursor, &["="]) {
            cursor += 1;
        }
        let value = tokens
            .get(cursor)
            .ok_or("incomplete table option")?
            .to_ascii_lowercase();
        match option.as_str() {
            "ENGINE" if matches!(value.as_str(), "innodb" | "myisam") => (),
            "CHARSET" | "CHARACTER" if matches!(value.as_str(), "utf8" | "utf8mb4") => (),
            "COLLATE" if value.ends_with("_ci") => (),
            "COMMENT" if value.starts_with('\'') => (),
            _ => return Err("remove unsupported table options".into()),
        }
        cursor += 1;
    }
    let table_sql = format!(
        "{} ({})",
        tokens[..=position].join(" "),
        definitions.join(", ")
    );
    indexes.insert(0, table_sql);
    Ok(indexes)
}

pub(super) fn conditional_table(sql: &str) -> ResultOf<Option<&str>> {
    let tokens = lex(sql)?;
    if at(&tokens, 0, &["CREATE", "TABLE", "IF", "NOT", "EXISTS"]) {
        return Ok(Some(identifier(*tokens.get(5).ok_or("missing table")?)?));
    }
    Ok(None)
}
pub(super) fn translate(sql: &str) -> ResultOf<Vec<String>> {
    if sql.len() > 65536 || sql.contains('\0') {
        return Err("invalid or oversized SQL".into());
    }
    // Default MySQL treats double quotes as string delimiters. SQLite would
    // silently turn "owner" into a column when such a column exists.
    let normalized: Vec<std::borrow::Cow<'_, str>> = lex(sql)?
        .into_iter()
        .map(|token| {
            if token.starts_with('"') {
                let body = token[1..token.len() - 1]
                    .replace("\"\"", "\"")
                    .replace(char::from(39), "''");
                std::borrow::Cow::Owned(format!("'{body}'"))
            } else {
                std::borrow::Cow::Borrowed(token)
            }
        })
        .collect();
    let mut tokens: Vec<&str> = normalized.iter().map(|token| token.as_ref()).collect();
    let prefix = tokens
        .iter()
        .take(2)
        .filter(|s| s.bytes().all(|b| b.is_ascii_alphabetic()))
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let translated = (|| -> ResultOf<Vec<String>> {
        if at(&tokens, 0, &["CREATE", "TABLE"]) {
            return create(&tokens);
        }
        if at(&tokens, 0, &["ALTER", "TABLE"]) {
            if at(&tokens, 3, &["MODIFY"]) || at(&tokens, 3, &["CHANGE"]) {
                return Err("rebuild the table explicitly".into());
            }
            if at(&tokens, 3, &["ADD"]) {
                let start = 4 + usize::from(at(&tokens, 4, &["COLUMN"]));
                if start >= tokens.len() {
                    return Err("name the added column".into());
                }
                return Ok(vec![format!(
                    "{} {}",
                    tokens[..start].join(" "),
                    column(&tokens[start..])?
                )]);
            }
        }
        if at(&tokens, 0, &["CREATE", "INDEX"]) || at(&tokens, 0, &["CREATE", "UNIQUE", "INDEX"]) {
            if let Some(i) = tokens
                .windows(2)
                .position(|w| at(w, 0, &["USING", "BTREE"]))
            {
                tokens.drain(i..i + 2);
            }
            let key = 2 + usize::from(at(&tokens, 1, &["UNIQUE"]));
            let key = key
                + if at(&tokens, key, &["IF", "NOT", "EXISTS"]) {
                    3
                } else {
                    0
                };
            if !at(&tokens, key + 1, &["ON"]) || tokens.len() <= key + 2 {
                return Err("use CREATE INDEX name ON table (...)".into());
            }
            return Ok(vec![format!(
                "{} {} {}",
                tokens[..key].join(" "),
                index_name(tokens[key + 2], tokens[key])?,
                tokens[key + 1..].join(" ")
            )]);
        }
        if at(&tokens, 0, &["DROP", "INDEX"]) && tokens.len() == 5 && at(&tokens, 3, &["ON"]) {
            return Ok(vec![format!(
                "DROP INDEX {}",
                index_name(tokens[4], tokens[2])?
            )]);
        }
        Ok(vec![expression(&tokens, false)?])
    })();
    translated.map_err(|why| format!("{prefix}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_text_is_not_sql() {
        assert_eq!(
            translate("SELECT 'NOW(); ''RAND()''' /* NOW() */ , NOW(); -- end").unwrap()[0],
            "SELECT 'NOW(); ''RAND()''' , CURRENT_TIMESTAMP"
        );
        assert!(translate("SELECT 1; SELECT 2").is_err());
        assert!(translate("SELECT 'unterminated").is_err());
    }
    #[test]
    fn table_and_upsert() {
        let database = rusqlite::Connection::open_in_memory().unwrap();
        let statements=translate("CREATE TABLE IF NOT EXISTS notes (id INT(11) UNSIGNED NOT NULL AUTO_INCREMENT, label VARCHAR(40) COMMENT 'a', PRIMARY KEY(id), UNIQUE KEY note_label (label)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4").unwrap();
        assert_eq!(statements.len(), 2);
        for sql in statements {
            database.execute(&sql, []).unwrap();
        }
        let statement = translate(
            "INSERT INTO notes(label) VALUES (?) ON DUPLICATE KEY UPDATE label=VALUES(label)",
        )
        .unwrap();
        for label in ["One", "ONE"] {
            database.execute(&statement[0], [label]).unwrap();
        }
        assert_eq!(
            database
                .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    #[test]
    fn double_quoted_values_never_become_columns() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE t(owner TEXT)", []).unwrap();
        db.execute("INSERT INTO t VALUES(?)", ["wrong"]).unwrap();
        let sql = translate(r#"SELECT "owner", "it's ""fine""" FROM t"#).unwrap();
        let row: (String, String) = db
            .query_row(&sql[0], [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!(row, ("owner".into(), "it's \"fine\"".into()));
    }
    #[test]
    fn no_silent_rebuild() {
        assert!(translate("ALTER TABLE notes CHANGE x y INT").is_err());
        assert!(translate("CREATE TABLE notes (label TEXT, KEY by_label (label(8)))").is_err());
    }

    #[test]
    fn sqlite_executes_the_forms() {
        let database = rusqlite::Connection::open_in_memory().unwrap();
        for input in [
            "CREATE TABLE log (id BIGINT PRIMARY KEY AUTO_INCREMENT, owner TINYINT(1), kind ENUM('a','b'), body LONGTEXT, stamp DATETIME, created TIMESTAMP DEFAULT CURRENT_TIMESTAMP, fee DECIMAL(10,2), KEY by_owner(owner)) ENGINE=InnoDB CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='KEY'",
            "INSERT IGNORE INTO log(id,owner,kind,body,stamp,fee) VALUES (1,1,'a','x',NOW(),0.25)",
            "REPLACE INTO log(id,owner,kind,body,stamp,fee) VALUES (1,2,'b','y',CURRENT_TIMESTAMP(),2.50)",
            "ALTER TABLE log ADD COLUMN city VARCHAR(64) COLLATE utf8mb4_general_ci",
            "CREATE INDEX ix USING BTREE ON log(city)",
            "DROP INDEX ix ON log",
            "CREATE UNIQUE INDEX ix ON log(body) USING BTREE",
            "DROP INDEX by_owner ON log",
            "UPDATE log SET city=IF(owner=2,CONCAT(body,' City'),'no')",
        ] {
            for statement in translate(input).unwrap() {
                database
                    .execute(&statement, [])
                    .unwrap_or_else(|error| panic!("{statement}: {error}"));
            }
        }
        let literal = "it's `ENGINE=InnoDB`; -- no";
        for (query, wanted) in [
            ("SELECT 'it''s `ENGINE=InnoDB`; -- no' /* NOW() */", literal),
            ("SELECT IFNULL(NULL,city) FROM log LIMIT 0,1", "y City"),
            (
                "SELECT DATE_ADD('2024-01-31 12:00:00', INTERVAL 1 MONTH)",
                "2024-02-29 12:00:00",
            ),
            (
                "SELECT DATE_SUB('2024-01-01 00:00:00', INTERVAL 1 DAY)",
                "2023-12-31 00:00:00",
            ),
            ("SELECT typeof(UNIX_TIMESTAMP())", "integer"),
            ("SELECT typeof(RAND())", "real"),
            ("SELECT typeof(CONCAT(NULL,'x'))", "null"),
            ("SELECT body FROM `log` WHERE kind='B'", "y"),
        ] {
            let statement = translate(query).unwrap();
            let result = database
                .query_row(&statement[0], [], |row| row.get::<_, String>(0))
                .unwrap();
            assert_eq!(result, wanted);
        }
    }
}
