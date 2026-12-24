// SPDX-License-Identifier: AGPL-3.0-or-later

use std::sync::Arc;
use std::time::{Duration, Instant};

use mlua::serde::ser::Options as SerializeOptions;
use mlua::{Error, Function, Lua, LuaOptions, LuaSerdeExt, Result, StdLib, Table, Value, VmState};
use serde::{Deserialize, Serialize};
use vertex_render::TextRenderer;
use vertex_xopp::{Background, Color, Element, Layer, Page};

use crate::elements::{Shape, color_name, parse_color, parse_style};
use crate::{API, Action, Context, Field, PluginError};

const MEMORY: usize = 256 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(3);
const MAX_ACTIONS: usize = 10_000;

/// Something that a plugin offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub id: String,
    pub label: String,
    /// Shortcuts in the notation of the application.
    pub keys: String,
}

#[derive(Default)]
struct State {
    context: Context,
    /// Elements that the script has seen.
    sources: Vec<Arc<Element>>,
    texts: Option<TextRenderer>,
    actions: Vec<Action>,
    commands: Vec<(Command, Function)>,
    answer: Option<Function>,
    deadline: Option<Instant>,
    /// Commands can only be added while the plugin is loaded.
    loaded: bool,
}

/// A script that was loaded.
pub struct Plugin {
    lua: Lua,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPage {
    width: Option<f64>,
    height: Option<f64>,
    color: Option<String>,
    style: Option<String>,
    #[serde(default)]
    elements: Vec<Shape>,
}

#[derive(Serialize)]
struct PageInfo {
    index: usize,
    count: usize,
    width: f64,
    height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<&'static str>,
}

fn wrong(message: &str) -> Error {
    Error::RuntimeError(message.to_owned())
}

/// Plain tables, which scripts can copy and extend.
fn to_table(lua: &Lua, value: &impl Serialize) -> Result<Value> {
    let options = SerializeOptions::new().set_array_metatable(false);
    lua.to_value_with(value, options)
}

fn with<T>(lua: &Lua, change: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
    let mut state = lua
        .app_data_mut::<State>()
        .ok_or_else(|| wrong("the plugin was closed"))?;
    change(&mut state)
}

fn act(lua: &Lua, action: Action) -> Result<()> {
    with(lua, |state| {
        if state.actions.len() >= MAX_ACTIONS {
            return Err(wrong("the plugin does too much at once"));
        }
        state.actions.push(action);
        Ok(())
    })
}

fn read(lua: &Lua, elements: &[Arc<Element>]) -> Result<Value> {
    let shapes = with(lua, |state| {
        let mut texts = state.texts.take().unwrap_or_default();
        let shapes: Vec<_> = elements
            .iter()
            .map(|element| {
                state.sources.push(element.clone());
                Shape::read(element, state.sources.len() - 1, &mut texts)
            })
            .collect();
        state.texts = Some(texts);
        Ok(shapes)
    })?;
    to_table(lua, &shapes)
}

fn write(lua: &Lua, shapes: Value) -> Result<Vec<Element>> {
    let shapes: Vec<Shape> = lua.from_value(shapes)?;
    with(lua, |state| {
        let shapes = shapes.into_iter();
        shapes.map(|shape| shape.write(&state.sources)).collect()
    })
}

fn page_info(lua: &Lua, (): ()) -> Result<Value> {
    let info = with(lua, |state| {
        let context = &state.context;
        let page = context.pages.get(context.page);
        let page = page.ok_or_else(|| wrong("there is no page"))?;
        let (color, style) = match &page.background {
            Background::Solid { color, style, .. } => {
                (Some(color_name(*color)), Some(style.name()))
            }
            _ => (None, None),
        };
        Ok(PageInfo {
            index: context.page + 1,
            count: context.pages.len(),
            width: page.width,
            height: page.height,
            color,
            style,
        })
    })?;
    to_table(lua, &info)
}

/// The visible elements of a page, the current one by default.
fn elements(lua: &Lua, page: Option<usize>) -> Result<Value> {
    let elements = with(lua, |state| {
        let index = match page {
            Some(page) => page.checked_sub(1),
            None => Some(state.context.page),
        };
        let page = index.and_then(|index| state.context.pages.get(index));
        let page = page.ok_or_else(|| wrong("there is no such page"))?;
        let layers = page.layers.iter().filter(|layer| layer.visible);
        let elements = layers.flat_map(|layer| layer.elements.iter().cloned());
        Ok(elements.collect::<Vec<_>>())
    })?;
    read(lua, &elements)
}

fn selection(lua: &Lua, (): ()) -> Result<Value> {
    let selection = with(lua, |state| Ok(state.context.selection.clone()))?;
    read(lua, &selection)
}

fn move_shape(lua: &Lua, (table, x, y): (Table, f64, f64)) -> Result<()> {
    let mut shape: Shape = lua.from_value(Value::Table(table.clone()))?;
    shape.shift([x, y]);
    let Value::Table(moved) = to_table(lua, &shape)? else {
        return Ok(());
    };
    for name in ["offset", "bounds"] {
        table.set(name, moved.get::<Value>(name)?)?;
    }
    Ok(())
}

fn add_page(lua: &Lua, page: Value) -> Result<()> {
    let new: NewPage = lua.from_value(page)?;
    let shapes = new.elements;
    let page = with(lua, |state| {
        let context = &state.context;
        let default = Page::default();
        let current = context.pages.get(context.page).unwrap_or(&default);
        let width = new.width.unwrap_or(current.width);
        let height = new.height.unwrap_or(current.height);
        if ![width, height]
            .iter()
            .all(|size| (10.0..=5000.0).contains(size))
        {
            return Err(wrong("pages are between 10 and 5000 units large"));
        }
        let color = new.color.as_deref().map(parse_color).transpose()?;
        let style = new.style.as_deref().map(parse_style).transpose()?;
        let elements = shapes.into_iter();
        let elements = elements.map(|shape| shape.write(&state.sources).map(Arc::new));
        Ok(Page {
            width,
            height,
            background: Background::Solid {
                color: color.unwrap_or(Color::WHITE),
                style: style.unwrap_or_default(),
                config: String::new(),
            },
            background_name: None,
            background_visible: true,
            layers: vec![Layer {
                elements: elements.collect::<Result<_>>()?,
                ..Layer::default()
            }],
        })
    })?;
    act(lua, Action::AddPage(page))
}

fn command(lua: &Lua, table: Table) -> Result<()> {
    let id: String = table.get("id")?;
    let label: Option<String> = table.get("label")?;
    let keys: Option<String> = table.get("keys")?;
    let run: Function = table.get("run")?;
    let valid = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    if id.is_empty() || !id.chars().all(valid) {
        return Err(wrong(
            "the id of a command consists of letters, digits, and dashes",
        ));
    }
    with(lua, |state| {
        if state.loaded {
            return Err(wrong(
                "commands can only be added while the plugin is loaded",
            ));
        }
        if state.commands.iter().any(|(command, _)| command.id == id) {
            return Err(wrong("two commands have the same id"));
        }
        let command = Command {
            label: label.unwrap_or_else(|| id.clone()),
            id,
            keys: keys.unwrap_or_default(),
        };
        state.commands.push((command, run));
        Ok(())
    })
}

fn ask(lua: &Lua, table: Table) -> Result<()> {
    let done: Function = table.get("done")?;
    let mut fields = vec![];
    for field in table.get::<Table>("fields")?.sequence_values::<Table>() {
        let field = field?;
        let id: String = field.get("id")?;
        fields.push(Field {
            label: field
                .get::<Option<String>>("label")?
                .unwrap_or_else(|| id.clone()),
            value: field.get::<Option<String>>("value")?.unwrap_or_default(),
            id,
        });
    }
    let title = table.get("title")?;
    with(lua, |state| {
        if state.answer.replace(done).is_some() {
            return Err(wrong("only one question can be asked at a time"));
        }
        Ok(())
    })?;
    act(lua, Action::Ask { title, fields })
}

fn interface(lua: &Lua) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("api", API)?;
    table.set("command", lua.create_function(command)?)?;
    table.set("page", lua.create_function(page_info)?)?;
    table.set("elements", lua.create_function(elements)?)?;
    table.set("selection", lua.create_function(selection)?)?;
    table.set("move", lua.create_function(move_shape)?)?;
    let add = |lua: &Lua, shapes: Value| act(lua, Action::Add(write(lua, shapes)?));
    table.set("add", lua.create_function(add)?)?;
    let replace =
        |lua: &Lua, shapes: Value| act(lua, Action::ReplaceSelection(write(lua, shapes)?));
    table.set("replace", lua.create_function(replace)?)?;
    let delete = |lua: &Lua, (): ()| act(lua, Action::DeleteSelection);
    table.set("delete", lua.create_function(delete)?)?;
    table.set("add_page", lua.create_function(add_page)?)?;
    let message = |lua: &Lua, text: String| act(lua, Action::Message(text));
    table.set("message", lua.create_function(message)?)?;
    let run = |lua: &Lua, id: String| act(lua, Action::Run(id));
    table.set("run", lua.create_function(run)?)?;
    table.set("ask", lua.create_function(ask)?)?;
    Ok(table)
}

impl Plugin {
    /// Runs the script, which registers its commands.
    pub fn load(name: &str, script: &str) -> std::result::Result<Self, PluginError> {
        let libraries = StdLib::TABLE
            | StdLib::STRING
            | StdLib::MATH
            | StdLib::UTF8
            | StdLib::BIT
            | StdLib::COROUTINE;
        let lua = Lua::new_with(libraries, LuaOptions::new())?;
        lua.set_memory_limit(MEMORY)?;
        lua.set_app_data(State::default());
        let globals = lua.globals();
        for name in ["require", "loadstring", "collectgarbage"] {
            globals.set(name, Value::Nil)?;
        }
        globals.set("vertex", interface(&lua)?)?;
        let print = |lua: &Lua, value: Value| act(lua, Action::Message(value.to_string()?));
        globals.set("print", lua.create_function(print)?)?;
        lua.set_interrupt(|lua| {
            let late = with(lua, |state| {
                Ok(state
                    .deadline
                    .is_some_and(|deadline| Instant::now() > deadline))
            });
            // Whoever holds the state is not the script.
            if late.unwrap_or(false) {
                return Err(wrong("the plugin takes too long"));
            }
            Ok(VmState::Continue)
        });
        lua.sandbox(true)?;
        let plugin = Self { lua };
        plugin.start(Context::default())?;
        plugin
            .lua
            .load(script)
            .set_name(format!("={name}"))
            .exec()?;
        with(&plugin.lua, |state| {
            state.loaded = true;
            state.commands.shrink_to_fit();
            Ok(())
        })?;
        Ok(plugin)
    }

    pub fn commands(&self) -> Vec<Command> {
        let commands = with(&self.lua, |state| {
            let commands = state.commands.iter().map(|(command, _)| command.clone());
            Ok(commands.collect())
        });
        commands.unwrap_or_default()
    }

    fn start(&self, context: Context) -> Result<()> {
        with(&self.lua, |state| {
            state.context = context;
            state.sources.clear();
            state.actions.clear();
            state.deadline = Some(Instant::now() + PATIENCE);
            Ok(())
        })
    }

    /// The context is released, so that the document does not stay in memory.
    fn finish(&self) -> Result<Vec<Action>> {
        with(&self.lua, |state| {
            state.context = Context::default();
            state.sources.clear();
            Ok(std::mem::take(&mut state.actions))
        })
    }

    pub fn run(&self, id: &str, context: Context) -> std::result::Result<Vec<Action>, PluginError> {
        let function = with(&self.lua, |state| {
            state.answer = None;
            let mut commands = state.commands.iter();
            let command = commands.find(|(command, _)| command.id == id);
            Ok(command.map(|(_, run)| run.clone()))
        })?;
        let function = function.ok_or_else(|| PluginError::MissingCommand(id.to_owned()))?;
        self.start(context)?;
        let result = function.call::<()>(());
        let actions = self.finish()?;
        result?;
        Ok(actions)
    }

    /// Continues after [`Action::Ask`] with a value for every field.
    pub fn answer(
        &self,
        values: &[(String, String)],
        context: Context,
    ) -> std::result::Result<Vec<Action>, PluginError> {
        let Some(function) = with(&self.lua, |state| Ok(state.answer.take()))? else {
            return Ok(vec![]);
        };
        self.start(context)?;
        let pairs = values
            .iter()
            .map(|(id, value)| (id.as_str(), value.as_str()));
        let result = self.lua.create_table_from(pairs);
        let result = result.and_then(|values| function.call::<()>(values));
        let actions = self.finish()?;
        result?;
        Ok(actions)
    }
}
