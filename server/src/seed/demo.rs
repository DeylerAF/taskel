//! The demo data of `seed --demo` (milestone M7-A; decisions in `docs/milestones/M7-closing.md`).
//!
//! A believable installation of a software company that works for three clients: five team members (two of them
//! administrators), three client organisations with two users each (AI consent on for two, off for one), four projects, sixty
//! tasks in every status with estimates and due dates, six weeks of time entries on working days (several people, billable and
//! not), twenty-five tickets in every status with their threads (public replies, internal notes, one draft written with Claude),
//! a few small files, unread marks, and changes made through MCP by Claude, which carry the "via Claude" mark.
//!
//! Every record is written through the domain services, so the rules, the keys and the activity log are the real ones. The
//! dates count back from the day the command runs, in the zone of the accounts (`America/Costa_Rica`), and every text is fixed:
//! the same day gives the same data. The accounts are written in one transaction when the database has no users; the rest is
//! written by the services, one transaction each. A failure after that point names the step, and the database then needs to
//! be emptied before a new run (`SeedError::DemoStopped`).

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::America::Costa_Rica as ZONE;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    actor::{Actor, Credential},
    auth::passwords,
    config::Config,
    domain::{
        access::Permission,
        activity::{self, Entry},
        api_tokens::{self, CreateToken},
        attachments::{self, UploadedFile},
        clients,
        common::{Clearable, Locale, UserKind, UserRole, Via},
        mcp_calls::{self, NewCall},
        projects::{self, CreateProject},
        tasks::{self, CreateTask, CreateTaskComment, TaskKind, TaskPriority, TaskStatus},
        ticket_messages::{self, CreateTicketMessage, MessageVisibility},
        tickets::{
            self, CreateTicket, TicketAnswer, TicketKind, TicketPriority, TicketStatus,
            UpdateTicket,
        },
        time::{self, CreateTimeEntry, StartTimer},
        users::{self, DEFAULT_TIMEZONE, NewUser},
        validation,
    },
    error::AppError,
    seed::{SEED_PNG, SeedError, is_localhost_url},
};

/// The client label of every change made through MCP: the name Claude's connector shows in the activity log.
const CLAUDE: &str = "Claude";

/// How many weeks of time entries the demo writes, counted back from today.
const WEEKS: i64 = 6;

/// One staff member of the demo: index in [`STAFF`] is the number the tables use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemoPerson {
    pub email: &'static str,
    pub name: &'static str,
    pub role: UserRole,
    /// The index of the client of a client user; `None` for staff.
    pub client: Option<usize>,
}

const JANE: usize = 0;
const JOHN: usize = 1;
const ALICE: usize = 2;
const BOB: usize = 3;
const CAROL: usize = 4;

const STAFF: [DemoPerson; 5] = [
    DemoPerson {
        email: "jane.doe@demo.test",
        name: "Jane Doe",
        role: UserRole::Admin,
        client: None,
    },
    DemoPerson {
        email: "john.doe@demo.test",
        name: "John Doe",
        role: UserRole::Admin,
        client: None,
    },
    DemoPerson {
        email: "alice.smith@demo.test",
        name: "Alice Smith",
        role: UserRole::Member,
        client: None,
    },
    DemoPerson {
        email: "bob.jones@demo.test",
        name: "Bob Jones",
        role: UserRole::Member,
        client: None,
    },
    DemoPerson {
        email: "carol.white@demo.test",
        name: "Carol White",
        role: UserRole::Member,
        client: None,
    },
];

/// The client users of the demo; index 0 and 1 belong to the first client, 2 and 3 to the second, 4 and 5 to the third.
const CLIENT_USERS: [DemoPerson; 6] = [
    DemoPerson {
        email: "dave.miller@initech.test",
        name: "Dave Miller",
        role: UserRole::ClientAdmin,
        client: Some(0),
    },
    DemoPerson {
        email: "erin.brown@initech.test",
        name: "Erin Brown",
        role: UserRole::ClientUser,
        client: Some(0),
    },
    DemoPerson {
        email: "grace.wilson@contoso.test",
        name: "Grace Wilson",
        role: UserRole::ClientAdmin,
        client: Some(1),
    },
    DemoPerson {
        email: "frank.moore@contoso.test",
        name: "Frank Moore",
        role: UserRole::ClientUser,
        client: Some(1),
    },
    DemoPerson {
        email: "henry.taylor@northwind.test",
        name: "Henry Taylor",
        role: UserRole::ClientAdmin,
        client: Some(2),
    },
    DemoPerson {
        email: "ivy.clark@northwind.test",
        name: "Ivy Clark",
        role: UserRole::ClientUser,
        client: Some(2),
    },
];

/// A client organisation of the demo: its slug, its name and whether its ticket text may go to an AI model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DemoClient {
    slug: &'static str,
    name: &'static str,
    ai_enabled: bool,
}

const CLIENTS: [DemoClient; 3] = [
    DemoClient {
        slug: "initech",
        name: "Initech",
        ai_enabled: true,
    },
    DemoClient {
        slug: "contoso",
        name: "Contoso Dental",
        ai_enabled: true,
    },
    DemoClient {
        slug: "northwind",
        name: "Northwind Logistics",
        ai_enabled: false,
    },
];

/// A project of the demo: its key, its name, its description and the index of its client (`None`: internal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DemoProject {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    client: Option<usize>,
}

const INI: usize = 0;
const CON: usize = 1;
const NWD: usize = 2;
const PLT: usize = 3;

const PROJECTS: [DemoProject; 4] = [
    DemoProject {
        key: "INI",
        name: "Tienda online",
        description: "Pedidos en línea de Initech: catálogo, carrito, pagos y facturas.",
        client: Some(0),
    },
    DemoProject {
        key: "CON",
        name: "Agenda de citas",
        description: "Reservas, recordatorios y confirmaciones de las citas de la clínica.",
        client: Some(1),
    },
    DemoProject {
        key: "NWD",
        name: "Seguimiento de envíos",
        description: "Estado de los envíos y los albaranes para el portal de Northwind.",
        client: Some(2),
    },
    DemoProject {
        key: "PLT",
        name: "Plataforma y operaciones",
        description: "Trabajo interno del equipo: copias, entornos, documentación y herramientas.",
        client: None,
    },
];

/// One task of the demo: its project index, title, kind, priority, status, assignee (an index of [`STAFF`]), estimate in
/// minutes, due date as days from today, and description.
type TaskRow = (
    usize,
    &'static str,
    TaskKind,
    TaskPriority,
    TaskStatus,
    Option<usize>,
    Option<i32>,
    Option<i64>,
    &'static str,
);

/// The sixty tasks of the demo, in the order they are created. Keys are `<project>-<number>` in this order within a project.
#[rustfmt::skip]
const TASKS: [TaskRow; 60] = [
    (INI, "Catálogo con búsqueda por referencia", TaskKind::Task, TaskPriority::Medium, TaskStatus::Done, Some(ALICE), Some(480), Some(-20), "Buscar también por código de referencia, con resultados en menos de un segundo."),
    (INI, "Carrito de compra con cantidades", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(BOB), Some(360), Some(-18), ""),
    (INI, "Pasarela de pago con tarjeta", TaskKind::Task, TaskPriority::Urgent, TaskStatus::InProgress, Some(ALICE), Some(960), Some(6), "Cobro con tarjeta en modo de pruebas, después en producción, con devoluciones desde el panel."),
    (INI, "Facturación automática al confirmar el pedido", TaskKind::Task, TaskPriority::High, TaskStatus::InProgress, Some(ALICE), Some(720), Some(10), ""),
    (INI, "Cálculo del IVA por línea de factura", TaskKind::Bug, TaskPriority::High, TaskStatus::Done, Some(BOB), Some(180), Some(-9), ""),
    (INI, "Mostrar el stock real por almacén", TaskKind::Task, TaskPriority::Medium, TaskStatus::InReview, Some(BOB), Some(300), Some(2), ""),
    (INI, "Página de contacto con formulario", TaskKind::Task, TaskPriority::Low, TaskStatus::Done, Some(CAROL), Some(120), Some(-25), ""),
    (INI, "Importar tarifas desde una hoja de cálculo", TaskKind::Improvement, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(600), Some(14), "Leer el archivo del proveedor, mostrar las diferencias y pedir confirmación antes de aplicarlas."),
    (INI, "Plantilla del correo de pedido confirmado", TaskKind::Task, TaskPriority::Low, TaskStatus::Todo, Some(CAROL), Some(150), Some(8), ""),
    (INI, "Versión móvil del catálogo", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, Some(BOB), Some(900), None, ""),
    (INI, "Exportar los pedidos del mes a CSV", TaskKind::Task, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(240), Some(12), ""),
    (INI, "Revisar los permisos del panel de administración", TaskKind::Task, TaskPriority::High, TaskStatus::InReview, Some(JOHN), Some(90), Some(-3), ""),
    (INI, "Textos de las cookies y del aviso de privacidad", TaskKind::Task, TaskPriority::Low, TaskStatus::Backlog, None, Some(120), None, ""),
    (INI, "Descuentos por volumen en la tarifa", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Canceled, Some(BOB), Some(300), None, "Se descarta: el cliente prefiere gestionarlos con ofertas manuales."),
    (INI, "El cambio de dirección de envío no se guarda", TaskKind::Bug, TaskPriority::High, TaskStatus::Todo, Some(BOB), Some(60), Some(-2), ""),
    (INI, "Pruebas de regresión del carrito", TaskKind::Task, TaskPriority::Medium, TaskStatus::Backlog, Some(CAROL), Some(240), None, ""),
    (CON, "Recordatorio de cita por SMS 24 horas antes", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(BOB), Some(480), Some(-15), ""),
    (CON, "Reprogramar una cita desde el correo", TaskKind::Task, TaskPriority::Medium, TaskStatus::Done, Some(ALICE), Some(600), Some(-21), ""),
    (CON, "Ficha de paciente con alergias y medicación", TaskKind::Task, TaskPriority::High, TaskStatus::InProgress, Some(ALICE), Some(840), Some(12), "Campos estructurados y control de cambios, con el historial visible para la clínica."),
    (CON, "Importar la agenda del sistema anterior", TaskKind::Task, TaskPriority::Urgent, TaskStatus::InProgress, Some(JOHN), Some(360), Some(4), ""),
    (CON, "Bloqueo de huecos en festivos", TaskKind::Improvement, TaskPriority::Medium, TaskStatus::Todo, Some(BOB), Some(180), Some(9), ""),
    (CON, "Sincronizar con el calendario del odontólogo", TaskKind::Improvement, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(420), Some(18), ""),
    (CON, "Hora incorrecta en los recordatorios tras el cambio de horario", TaskKind::Bug, TaskPriority::High, TaskStatus::InReview, Some(ALICE), Some(120), Some(-1), ""),
    (CON, "Confirmación de asistencia con enlace firmado", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(BOB), Some(300), Some(-6), ""),
    (CON, "Permisos del personal de recepción", TaskKind::Task, TaskPriority::Medium, TaskStatus::Done, Some(JOHN), Some(90), Some(-12), ""),
    (CON, "Informe semanal de citas canceladas", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, None, Some(240), None, ""),
    (CON, "Revisión de los textos de los mensajes", TaskKind::Task, TaskPriority::Low, TaskStatus::Todo, Some(CAROL), Some(120), Some(5), ""),
    (CON, "Accesibilidad del formulario de reserva", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, Some(CAROL), Some(300), None, ""),
    (CON, "Exportar la agenda de un mes a PDF", TaskKind::Task, TaskPriority::Medium, TaskStatus::Todo, Some(JOHN), Some(180), Some(21), ""),
    (CON, "Copia de seguridad de la agenda", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(JOHN), Some(60), Some(-28), ""),
    (CON, "Migrar al nuevo calendario de la clínica", TaskKind::Task, TaskPriority::Medium, TaskStatus::Canceled, Some(ALICE), Some(500), None, ""),
    (NWD, "Estados de envío desde la API del transportista", TaskKind::Task, TaskPriority::Urgent, TaskStatus::InProgress, Some(BOB), Some(1200), Some(25), ""),
    (NWD, "Lectura de albaranes en PDF", TaskKind::Improvement, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(720), Some(30), ""),
    (NWD, "Aviso al cliente cuando el paquete sale del almacén", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(BOB), Some(360), Some(-10), ""),
    (NWD, "Mapa de rutas del reparto", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, None, Some(960), None, ""),
    (NWD, "Conciliar las entregas con las facturas del mes", TaskKind::Task, TaskPriority::High, TaskStatus::InReview, Some(JOHN), Some(480), Some(1), ""),
    (NWD, "Alertas de retraso de más de un día", TaskKind::Task, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(300), Some(7), ""),
    (NWD, "Unidades de palé mal mostradas", TaskKind::Bug, TaskPriority::Medium, TaskStatus::Done, Some(CAROL), Some(150), Some(-14), ""),
    (NWD, "Permisos por almacén para el personal de Northwind", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(JOHN), Some(240), Some(-19), ""),
    (NWD, "Integración con la API del transportista", TaskKind::Task, TaskPriority::Urgent, TaskStatus::InProgress, Some(ALICE), Some(1500), Some(45), ""),
    (NWD, "Historial de incidencias por envío", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, Some(BOB), Some(480), None, ""),
    (NWD, "Formato de fecha en la exportación", TaskKind::Bug, TaskPriority::Low, TaskStatus::InReview, Some(CAROL), Some(60), Some(-4), ""),
    (NWD, "Revisión de los textos del portal del cliente", TaskKind::Task, TaskPriority::Low, TaskStatus::Todo, Some(CAROL), Some(120), Some(3), ""),
    (NWD, "Pruebas de carga del listado de envíos", TaskKind::Task, TaskPriority::Medium, TaskStatus::Canceled, Some(BOB), Some(360), None, ""),
    (NWD, "Panel de incidencias abiertas", TaskKind::Task, TaskPriority::Low, TaskStatus::Backlog, None, Some(300), None, ""),
    (PLT, "Copia de seguridad de la base de datos cada noche", TaskKind::Task, TaskPriority::Urgent, TaskStatus::Done, Some(JOHN), Some(180), Some(-30), ""),
    (PLT, "Renovar el certificado del servidor", TaskKind::Task, TaskPriority::High, TaskStatus::Done, Some(JOHN), Some(60), Some(-16), ""),
    (PLT, "Plantilla para documentar decisiones", TaskKind::Task, TaskPriority::Low, TaskStatus::Done, Some(JANE), Some(120), Some(-22), ""),
    (PLT, "Entorno de pruebas para cada cliente", TaskKind::Improvement, TaskPriority::High, TaskStatus::InProgress, Some(ALICE), Some(900), Some(20), ""),
    (PLT, "Revisar las alertas del servidor de correo", TaskKind::Task, TaskPriority::Medium, TaskStatus::InProgress, Some(JOHN), Some(90), Some(2), ""),
    (PLT, "Guía de incorporación para personas nuevas", TaskKind::Task, TaskPriority::Medium, TaskStatus::Todo, Some(JANE), Some(240), Some(15), ""),
    (PLT, "Resumen semanal de horas automático", TaskKind::Improvement, TaskPriority::Medium, TaskStatus::Todo, Some(ALICE), Some(300), Some(24), ""),
    (PLT, "Actualizar las dependencias del proyecto", TaskKind::Task, TaskPriority::Medium, TaskStatus::InReview, Some(BOB), Some(180), Some(-2), ""),
    (PLT, "Documentar los límites del asistente", TaskKind::Task, TaskPriority::Medium, TaskStatus::InReview, Some(JANE), Some(120), Some(1), ""),
    (PLT, "Ordenar los permisos de las carpetas compartidas", TaskKind::Task, TaskPriority::Low, TaskStatus::Backlog, Some(JOHN), Some(120), None, ""),
    (PLT, "Medir el tiempo de respuesta de la API", TaskKind::Improvement, TaskPriority::Low, TaskStatus::Backlog, None, Some(240), None, ""),
    (PLT, "Plantilla de presentación para clientes", TaskKind::Task, TaskPriority::Low, TaskStatus::Todo, Some(CAROL), Some(150), Some(11), ""),
    (PLT, "Plan de formación en Claude para el equipo", TaskKind::Task, TaskPriority::Medium, TaskStatus::Backlog, Some(JANE), Some(90), None, ""),
    (PLT, "Pruebas de restauración de las copias", TaskKind::Task, TaskPriority::High, TaskStatus::Todo, Some(JOHN), Some(120), Some(30), ""),
    (PLT, "Migrar las reuniones a un calendario compartido", TaskKind::Task, TaskPriority::Low, TaskStatus::Canceled, None, Some(60), None, ""),
];

/// One ticket of the demo: the index of its client, the index of its reporter in [`CLIENT_USERS`], kind, priority, the index of
/// its project, title, description, final status, age in days when it was made, the index of the staff member who handles it,
/// whether staff add an internal note, and whether the triage is made through MCP.
type TicketRow = (
    usize,
    usize,
    TicketKind,
    TicketPriority,
    usize,
    &'static str,
    &'static str,
    TicketStatus,
    i64,
    usize,
    bool,
    bool,
);

/// The twenty-five tickets of the demo, in the order they are made. Statuses: three new, four triaged, four in progress, four
/// waiting for the client, four resolved, four closed and two rejected.
#[rustfmt::skip]
const TICKETS: [TicketRow; 25] = [
    (0, 1, TicketKind::Bug, TicketPriority::High, INI, "El precio no se actualiza al cambiar la tarifa del proveedor", "Cuando cambio la tarifa de un proveedor, el catálogo sigue mostrando el precio anterior hasta que recargo la página. Pasa con los productos de pintura.", TicketStatus::New, 0, CAROL, false, false),
    (0, 0, TicketKind::Bug, TicketPriority::High, INI, "No puedo subir la factura en PDF desde el albarán", "Al intentar adjuntar la factura del mes en PDF aparece un mensaje de error y el archivo no se guarda. Con imágenes no pasa.", TicketStatus::Triaged, 2, CAROL, false, true),
    (0, 1, TicketKind::Question, TicketPriority::Low, INI, "¿Se puede pagar con transferencia bancaria?", "Algunos clientes prefieren pagar por transferencia. ¿La tienda lo permite o solo acepta tarjeta?", TicketStatus::InProgress, 5, BOB, true, false),
    (0, 1, TicketKind::Improvement, TicketPriority::Medium, INI, "Mostrar el stock de cada almacén en la ficha del producto", "Ahora solo sale el total. Necesitamos ver cuánto hay en el almacén central y en el de Getafe.", TicketStatus::WaitingClient, 6, ALICE, false, false),
    (0, 0, TicketKind::Bug, TicketPriority::High, INI, "El IVA sale mal en las líneas con descuento", "En las facturas con descuento por línea, el IVA se calcula sobre el precio sin descuento. Pasa en un pedido de la semana pasada.", TicketStatus::WaitingClient, 9, ALICE, true, false),
    (0, 0, TicketKind::Improvement, TicketPriority::Low, INI, "Guardar la última dirección de envío", "Cada vez hay que escribir la dirección de envío. Sería útil que la tienda recuerde la última que usamos.", TicketStatus::Triaged, 3, CAROL, false, true),
    (0, 0, TicketKind::Question, TicketPriority::Low, INI, "¿Cómo doy de alta a un nuevo empleado en la tienda?", "Entra una persona nueva la semana que viene. ¿Qué tengo que pedir para que pueda gestionar pedidos?", TicketStatus::Resolved, 8, CAROL, false, false),
    (0, 1, TicketKind::Bug, TicketPriority::Medium, INI, "El correo de confirmación llega sin el número de pedido", "El correo de pedido confirmado sale con el asunto bien, pero no incluye el número de pedido en el cuerpo.", TicketStatus::Closed, 10, CAROL, false, false),
    (0, 0, TicketKind::Improvement, TicketPriority::Low, INI, "Filtro por marca en el catálogo", "Nos gustaría filtrar por marca en el catálogo, como en otras tiendas de herramientas.", TicketStatus::Rejected, 12, BOB, false, false),
    (1, 3, TicketKind::Bug, TicketPriority::High, CON, "Los recordatorios salen con una hora de diferencia", "Desde el cambio de horario, los SMS de recordatorio salen una hora antes o después de la cita. Adjuntamos el registro del envío.", TicketStatus::InProgress, 4, ALICE, true, false),
    (1, 2, TicketKind::Question, TicketPriority::Low, CON, "¿Cómo cancelo una cita que ya envié?", "Un paciente nos ha pedido anular una cita que ya tiene confirmada. ¿Desde dónde se hace?", TicketStatus::New, 1, BOB, false, false),
    (1, 2, TicketKind::Improvement, TicketPriority::Low, CON, "Poner el logo de la clínica en el correo de confirmación", "El correo de confirmación debería llevar el logotipo nuevo de la clínica en la cabecera.", TicketStatus::Triaged, 3, CAROL, false, true),
    (1, 3, TicketKind::Bug, TicketPriority::Medium, CON, "El buscador de pacientes no encuentra apellidos con tilde", "Si busco Pérez no aparece nadie, pero con Perez sí. Pasa desde la última actualización.", TicketStatus::Resolved, 7, BOB, false, false),
    (1, 2, TicketKind::Bug, TicketPriority::High, CON, "No se guarda la alergia al editar la ficha", "Al editar una ficha y añadir una alergia, al guardar desaparece. Los demás campos sí se guardan.", TicketStatus::InProgress, 3, ALICE, true, false),
    (1, 3, TicketKind::Improvement, TicketPriority::Low, CON, "Vista semanal para la sala de espera", "Una vista de la semana en la pantalla de la sala de espera, con las citas de cada box.", TicketStatus::Closed, 11, BOB, false, false),
    (1, 2, TicketKind::Question, TicketPriority::Low, CON, "¿Se puede exportar la agenda de un mes a PDF?", "Necesitamos enviar a la gestoría la agenda del mes. ¿Hay alguna forma de exportarla?", TicketStatus::Resolved, 6, JOHN, false, false),
    (1, 3, TicketKind::Bug, TicketPriority::Urgent, CON, "La confirmación de asistencia da error en el móvil", "En el teléfono, al pulsar confirmar sale Error inesperado y la cita no se confirma. En el ordenador funciona.", TicketStatus::Closed, 9, CAROL, false, false),
    (2, 5, TicketKind::Bug, TicketPriority::High, NWD, "El estado del envío no cambia después de la entrega", "Los paquetes entregados siguen figurando como en reparto. Adjuntamos la captura del envío de ayer.", TicketStatus::InProgress, 4, ALICE, true, false),
    (2, 4, TicketKind::Question, TicketPriority::Low, NWD, "¿Por qué algunos albaranes no aparecen en la lista?", "Hay albaranes del mes pasado que no salen en el listado, aunque sí aparecen en la factura.", TicketStatus::Triaged, 2, CAROL, false, false),
    (2, 4, TicketKind::Improvement, TicketPriority::Medium, NWD, "Añadir la matrícula del camión en cada envío", "Queremos ver la matrícula del camión en cada envío para localizarlo desde el portal.", TicketStatus::WaitingClient, 6, BOB, false, false),
    (2, 5, TicketKind::Bug, TicketPriority::High, NWD, "El filtro por fecha excluye el último día del mes", "Al filtrar por el mes de marzo no salen los envíos del día 31. Con los demás meses funciona.", TicketStatus::Closed, 13, CAROL, false, false),
    (2, 4, TicketKind::Improvement, TicketPriority::Low, NWD, "Exportar las incidencias a hoja de cálculo", "Necesitamos las incidencias del mes en una hoja de cálculo para la reunión con el transportista.", TicketStatus::Resolved, 8, JOHN, false, false),
    (2, 5, TicketKind::Bug, TicketPriority::Medium, NWD, "Las notificaciones llegan duplicadas a dos personas", "Dos compañeras reciben cada aviso dos veces. Ya comprobamos que no están dadas de alta dos veces.", TicketStatus::New, 0, BOB, false, false),
    (2, 4, TicketKind::Question, TicketPriority::Low, NWD, "¿Podemos tener acceso para dos almacenes distintos?", "Trabajamos con el almacén de Coslada y el de Alcalá. ¿Se puede dar acceso a los dos con la misma cuenta?", TicketStatus::WaitingClient, 5, JOHN, false, false),
    (2, 4, TicketKind::Improvement, TicketPriority::Medium, NWD, "Aviso cuando un palé lleva más de 48 horas parado", "Un aviso en el portal cuando un palé lleva más de dos días sin movimiento.", TicketStatus::Rejected, 14, ALICE, false, false),
];

/// The index of the ticket whose draft Claude writes, and the tickets that get a file: a screenshot and a text log.
const DRAFT_TICKET: usize = 9;
const SCREENSHOT_TICKETS: [usize; 2] = [1, 17];
const LOG_TICKET: usize = 9;

/// The text of the staff's replies, notes and the client's follow-ups. Each ticket takes one of each by its index.
const FIRST_REPLIES: [&str; 4] = [
    "Gracias por avisarnos. Lo hemos recibido y lo revisamos hoy mismo.",
    "Hola. Hemos podido reproducir el problema en nuestro entorno de pruebas y lo estamos mirando.",
    "Buenos días. Hemos abierto la incidencia y te diremos algo en cuanto tengamos más información.",
    "Gracias por la consulta. Te respondemos con los pasos exactos en cuanto los tengamos confirmados.",
];
const PROGRESS_REPLIES: [&str; 3] = [
    "Ya tenemos localizada la causa. Preparamos el cambio y te avisamos cuando esté desplegado.",
    "Hemos corregido la parte principal. Falta comprobar un caso con descuentos antes de cerrarla.",
    "Seguimos con ello. Mañana tendrás una actualización por este mismo hilo.",
];
const WAITING_REPLIES: [&str; 2] = [
    "¿Nos puedes pasar el número del pedido o del envío afectado? Así lo miramos con exactitud.",
    "¿Podrías confirmar si el problema sigue después de cerrar sesión y volver a entrar?",
];
const FOLLOW_UPS: [&str; 3] = [
    "Sí, nos pasa siempre que cambiamos de tarifa. Hemos probado en otro navegador y ocurre igual.",
    "Lo hemos probado y sigue sin funcionar. Es urgente para la campaña de la semana que viene.",
    "Perfecto, gracias. Esperamos la actualización.",
];
const RESOLVED_REPLIES: [&str; 3] = [
    "Está corregido en la versión de hoy. Revisa tu caso y dinos si todo está bien.",
    "Hecho. El cambio está en producción desde esta mañana.",
    "Lo hemos resuelto y hemos añadido una prueba automática para que no vuelva a pasar.",
];
const REJECT_REPLIES: [&str; 2] = [
    "Gracias por la idea. Ahora mismo no entra en el alcance del servicio, pero la dejamos anotada para revisarla más adelante.",
    "Este comportamiento es el que indica el contrato del servicio. Si quieres, lo repasamos en la próxima reunión.",
];
const NOTES: [&str; 4] = [
    "Mirar primero si la caché del catálogo se invalida al importar tarifas.",
    "Cliente sensible: contestar antes de las 12:00 y avisar a John si hay retraso.",
    "Puede estar relacionado con la migración de la semana pasada. Confirmarlo antes de tocar el módulo.",
    "No dar fecha hasta tener la prueba en el entorno de pruebas.",
];
/// The draft that Claude writes for the ticket of [`DRAFT_TICKET`]: it stays a draft until a staff member sends it.
const CLAUDE_DRAFT: &str = "Hola, buenos días. Hemos revisado el registro que nos enviasteis: el recordatorio se calcula con la zona horaria del servidor y no con la de la clínica. Lo corregimos esta semana y te confirmamos por este mismo hilo.";
const CLAUDE_NOTE: &str = "El registro apunta a la zona horaria del servidor, no a la de la clínica. Antes de responder, confirmar la zona de la ficha de la clínica.";

/// The team's comments on tasks (`TASK_COMMENTS`): the position of the task in [`TASKS`], the author (an index of [`STAFF`]),
/// whether Claude writes it through MCP, and the text.
const TASK_COMMENTS: [(usize, usize, bool, &str); 8] = [
    (
        2,
        ALICE,
        false,
        "He dejado el modo de pruebas funcionando. Falta el reembolso parcial.",
    ),
    (
        18,
        ALICE,
        true,
        "Me falta la lista de alergias que nos ha pasado la clínica. La pido hoy.",
    ),
    (
        31,
        BOB,
        false,
        "La API del transportista responde, pero los estados vienen en otro idioma. Lo traduzco en el adaptador.",
    ),
    (
        48,
        ALICE,
        true,
        "Propongo un entorno por cliente con datos ficticios. Lo describo en la documentación.",
    ),
    (0, CAROL, false, "Probado en el móvil y en el ordenador."),
    (
        19,
        JANE,
        false,
        "Priorizad la importación antes de la campaña de recordatorios de la semana que viene.",
    ),
    (
        33,
        JOHN,
        false,
        "Confirmado con el transportista: el aviso sale desde el lunes.",
    ),
    (
        49,
        JOHN,
        false,
        "He revisado las alertas de la semana. Dos eran falsas.",
    ),
];

/// The tasks that Claude creates through MCP: title, description, assignee, estimate in minutes and due date in days.
const CLAUDE_TASKS: [(&str, &str, usize, i32, i64); 2] = [
    (
        "Redactar la política de respuesta a clientes",
        "Tiempos de respuesta por tipo de incidencia y quién firma cada respuesta.",
        JANE,
        120,
        9,
    ),
    (
        "Probar el asistente con datos ficticios",
        "Revisar que el borrador de incidencia no pide datos que el cliente no tiene.",
        JANE,
        90,
        -1,
    ),
];

/// The minutes of the time entries, in a rotation, and the notes some of them carry.
const MINUTES: [i64; 8] = [60, 90, 120, 45, 150, 30, 180, 75];
const WORK_NOTES: [&str; 6] = [
    "Revisión con el cliente",
    "Pruebas en el entorno de pruebas",
    "Preparación del cambio",
    "Respuesta a incidencias",
    "Documentación",
    "Reunión de seguimiento",
];

/// Who the demo is for, in the outcome: the accounts and how the password was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoOutcome {
    pub accounts: Vec<DemoAccount>,
    pub password: DemoPassword,
    pub counts: DemoCounts,
}

/// One account of the demo, as the command prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoAccount {
    pub email: &'static str,
    pub name: &'static str,
    pub role: UserRole,
}

/// Where the password of the demo accounts came from. A generated one is printed once; a given one is never printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DemoPassword {
    Given,
    Generated(String),
}

/// How many rows of each kind the demo wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DemoCounts {
    pub clients: i64,
    pub users: i64,
    pub projects: i64,
    pub tasks: i64,
    pub task_comments: i64,
    pub time_entries: i64,
    pub tickets: i64,
    pub ticket_messages: i64,
    pub drafts: i64,
    pub attachments: i64,
    pub mcp_calls: i64,
    pub api_tokens: i64,
    pub activity: i64,
}

/// The day of the run, the instant of the run and the local clock that dates count from.
#[derive(Debug, Clone, Copy)]
struct Clock {
    today: NaiveDate,
    now: DateTime<Utc>,
}

impl Clock {
    fn new(now: DateTime<Utc>) -> Self {
        Self {
            today: now.with_timezone(&ZONE).date_naive(),
            now,
        }
    }

    /// The local day `days` from today (negative: the past).
    fn day(&self, days: i64) -> NaiveDate {
        self.today
            .checked_add_signed(Duration::days(days))
            .unwrap_or(self.today)
    }

    /// The instant of `hour:minute` on the local day `days` from today. Costa Rica keeps no summer time, so the earliest
    /// instant is the only one; the run's own instant is the fallback that cannot be reached.
    fn at(&self, days: i64, hour: u32, minute: u32) -> DateTime<Utc> {
        let time = NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or(NaiveTime::MIN);
        ZONE.from_local_datetime(&self.day(days).and_time(time))
            .earliest()
            .map_or(self.now, |local| local.with_timezone(&Utc))
    }
}

/// The ids of the rows the demo wrote in its first transaction.
struct Team {
    staff: Vec<Uuid>,
    clients: Vec<Uuid>,
    client_users: Vec<Uuid>,
}

/// Fills the database with the demo data (`seed --demo`). It needs a localhost `TASKEL_PUBLIC_URL`, as `seed` does, and a database
/// without users. The password is `TASKEL_DEMO_PASSWORD`, or one generated here and returned, so the caller prints it once.
pub async fn run(
    db: &PgPool,
    config: &Config,
    now: DateTime<Utc>,
) -> Result<DemoOutcome, SeedError> {
    if !is_localhost_url(&config.public_url) {
        return Err(SeedError::NotLocalhost(config.public_url.clone()));
    }
    let (password, source) = match config.demo_password.as_deref() {
        Some(given) => (given.to_owned(), DemoPassword::Given),
        None => {
            let generated = generate_password();
            (generated.clone(), DemoPassword::Generated(generated))
        }
    };
    for person in STAFF.iter().chain(CLIENT_USERS.iter()) {
        validation::new_password("password", &password, person.email)?;
    }
    let hash = passwords::hash_blocking(password).await?;

    let clock = Clock::new(now);
    let mut tx = db.begin().await?;
    if users::lock_and_count(&mut tx).await? > 0 {
        return Err(SeedError::NotEmpty);
    }
    let team = create_people(&mut tx, &hash, now).await?;
    tx.commit().await?;

    // From here on every write is one service call with its own transaction, so a failure leaves the rows already written.
    fill_work(db, &config.data_dir, &team, &clock)
        .await
        .map_err(|err| SeedError::DemoStopped {
            reason: err.describe(),
        })?;
    let counts = demo_counts(db).await?;
    Ok(DemoOutcome {
        accounts: STAFF
            .iter()
            .chain(CLIENT_USERS.iter())
            .map(|person| DemoAccount {
                email: person.email,
                name: person.name,
                role: person.role,
            })
            .collect(),
        password: source,
        counts,
    })
}

/// A password of 24 random characters, URL-safe, printed once by the caller when it was not given.
fn generate_password() -> String {
    let mut bytes = [0_u8; 18];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The clients, the accounts and the two-role staff of the demo, in one transaction with their activity rows.
async fn create_people(
    conn: &mut PgConnection,
    hash: &str,
    now: DateTime<Utc>,
) -> Result<Team, AppError> {
    let mut clients = Vec::with_capacity(CLIENTS.len());
    for client in CLIENTS {
        let id = clients::insert(conn, client.name, client.slug, client.ai_enabled, now).await?;
        activity::record(
            conn,
            Entry {
                actor_id: None,
                via: Via::System,
                client_label: None,
                entity_type: "client",
                entity_id: Some(id),
                action: "client.created",
                data: json!({ "slug": client.slug, "ai_enabled": client.ai_enabled }),
            },
            now,
        )
        .await?;
        clients.push(id);
    }
    let mut staff = Vec::with_capacity(STAFF.len());
    for person in STAFF {
        staff.push(account(conn, hash, person, None, now).await?);
    }
    let mut client_users = Vec::with_capacity(CLIENT_USERS.len());
    for person in CLIENT_USERS {
        let client = person.client.and_then(|index| clients.get(index).copied());
        client_users.push(account(conn, hash, person, client, now).await?);
    }
    Ok(Team {
        staff,
        clients,
        client_users,
    })
}

/// One account with the demo password's hash, written by the domain's bootstrap (its activity row names the system).
async fn account(
    conn: &mut PgConnection,
    hash: &str,
    person: DemoPerson,
    client: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<Uuid, AppError> {
    users::bootstrap_on(
        conn,
        NewUser {
            email: person.email.to_owned(),
            name: person.name.to_owned(),
            kind: if person.client.is_some() {
                UserKind::Client
            } else {
                UserKind::Staff
            },
            role: person.role,
            client_id: client,
            locale: Locale::Es,
            timezone: DEFAULT_TIMEZONE.to_owned(),
        },
        Some(hash),
        now,
    )
    .await
}

/// An actor of the demo that acts in the web app (no session row is written for it: the demo has no sign-in).
fn web_actor(user: Uuid, kind: UserKind, role: UserRole, client: Option<Uuid>) -> Actor {
    actor(
        user,
        kind,
        role,
        client,
        Via::Web,
        None,
        Credential::Session(Uuid::nil()),
    )
}

/// An actor that acts through MCP with a personal token: its changes carry the "via Claude" mark.
fn mcp_actor(user: Uuid, role: UserRole, token: Uuid) -> Actor {
    actor(
        user,
        UserKind::Staff,
        role,
        None,
        Via::Mcp,
        Some(CLAUDE),
        Credential::PersonalToken(token),
    )
}

fn actor(
    user: Uuid,
    kind: UserKind,
    role: UserRole,
    client: Option<Uuid>,
    via: Via,
    label: Option<&str>,
    credential: Credential,
) -> Actor {
    Actor {
        user_id: user,
        kind,
        role,
        client_id: client,
        permissions: Permission::of_role(role),
        scope_all: true,
        via,
        client_label: label.map(str::to_owned),
        locale: Locale::Es,
        tz: ZONE,
        credential,
    }
}

/// Records one MCP call of the demo in the call log, as the MCP endpoint does for every tool call.
async fn log_call(
    db: &PgPool,
    user: Uuid,
    tool: &str,
    args: Value,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    mcp_calls::record(
        db,
        NewCall {
            user_id: user,
            client_label: Some(CLAUDE),
            tool,
            ok: true,
            duration_ms: 120,
            args: &args,
            result_chars: 400,
        },
        at,
    )
    .await
}

/// The personal token of a staff member for Claude. The token itself is not kept: only its id names the credential.
async fn claude_token(db: &PgPool, email: &str, now: DateTime<Utc>) -> Result<Uuid, AppError> {
    let created = api_tokens::issue_for_operator(
        db,
        email,
        CreateToken {
            name: CLAUDE.to_owned(),
            expires_in_days: None,
        },
        now,
    )
    .await?;
    Ok(created.item.id)
}

/// Everything after the accounts: projects, tasks, comments, time, tickets, files and the changes made through MCP.
async fn fill_work(
    db: &PgPool,
    data_dir: &std::path::Path,
    team: &Team,
    clock: &Clock,
) -> Result<(), AppError> {
    let jane = web_actor(team.staff[JANE], UserKind::Staff, UserRole::Admin, None);
    let mut seated = Vec::with_capacity(STAFF.len());
    for (index, person) in STAFF.iter().enumerate() {
        seated.push(web_actor(
            team.staff[index],
            UserKind::Staff,
            person.role,
            None,
        ));
    }

    for project in PROJECTS {
        projects::create(
            db,
            &jane,
            CreateProject {
                key: project.key.to_owned(),
                name: project.name.to_owned(),
                description: Some(project.description.to_owned()),
                client_id: project.client.map(|index| team.clients[index]),
                lead_id: Some(jane.user_id),
            },
            clock.at(-45, 9, 0),
        )
        .await?;
    }

    let jane_token = claude_token(db, STAFF[JANE].email, clock.at(-44, 9, 0)).await?;
    let alice_token = claude_token(db, STAFF[ALICE].email, clock.at(-44, 9, 5)).await?;
    let jane_mcp = mcp_actor(team.staff[JANE], UserRole::Admin, jane_token);
    let alice_mcp = mcp_actor(team.staff[ALICE], UserRole::Member, alice_token);

    let keys = create_tasks(db, &jane, team, clock).await?;
    for (position, (title, description, assignee, estimate, due)) in CLAUDE_TASKS.iter().enumerate()
    {
        let at = clock.at(-1, 11, 5 + position as u32);
        tasks::create(
            db,
            &jane_mcp,
            CreateTask {
                project: PROJECTS[PLT].key.to_owned(),
                title: (*title).to_owned(),
                description: Some((*description).to_owned()),
                status: Some(TaskStatus::Todo),
                priority: Some(TaskPriority::Medium),
                kind: Some(TaskKind::Task),
                assignee_id: Some(team.staff[*assignee]),
                estimate_minutes: Some(*estimate),
                due_date: Some(clock.day(*due)),
            },
            at,
        )
        .await?;
        log_call(
            db,
            team.staff[JANE],
            "create_task",
            json!({ "project": PROJECTS[PLT].key, "title": title }),
            at,
        )
        .await?;
    }

    for (index, (task, author, by_claude, text)) in TASK_COMMENTS.iter().enumerate() {
        let at = clock.at(-(index as i64 % 9), 16, 20 + index as u32);
        let key = keys.get(*task).ok_or_else(|| {
            AppError::Internal("a demo comment names a task that is not there".to_owned())
        })?;
        let comment = CreateTaskComment {
            body: (*text).to_owned(),
        };
        if *by_claude {
            tasks::comment(db, &alice_mcp, key, comment, at).await?;
            log_call(
                db,
                team.staff[ALICE],
                "add_task_comment",
                json!({ "key": key, "body": text }),
                at,
            )
            .await?;
        } else {
            tasks::comment(db, &seated[*author], key, comment, at).await?;
        }
    }

    let pool = work_pool(&keys);
    write_time(db, team, clock, &pool, &alice_mcp).await?;

    // A timer that is running now, as the desktop tray shows it.
    let timer_task = keys.get(2).cloned().unwrap_or_default();
    time::start(
        db,
        &seated[BOB],
        StartTimer {
            task: timer_task,
            note: Some("Pruebas del pago de prueba".to_owned()),
            stop_running: None,
        },
        clock.now - Duration::minutes(35),
    )
    .await?;

    write_tickets(db, data_dir, team, clock, &seated, &jane_mcp, &alice_mcp).await
}

/// Writes the sixty tasks in their order and returns their keys in that order.
async fn create_tasks(
    db: &PgPool,
    jane: &Actor,
    team: &Team,
    clock: &Clock,
) -> Result<Vec<String>, AppError> {
    let mut keys = Vec::with_capacity(TASKS.len());
    for (index, row) in TASKS.iter().enumerate() {
        let (project, title, kind, priority, status, assignee, estimate, due, description) = *row;
        let created = tasks::create(
            db,
            jane,
            CreateTask {
                project: PROJECTS[project].key.to_owned(),
                title: title.to_owned(),
                description: (!description.is_empty()).then(|| description.to_owned()),
                status: Some(status),
                priority: Some(priority),
                kind: Some(kind),
                assignee_id: assignee.map(|person| team.staff[person]),
                estimate_minutes: estimate,
                due_date: due.map(|days| clock.day(days)),
            },
            clock.at(-(12 + (index as i64 * 7) % 19), 9, 30),
        )
        .await?;
        keys.push(created.key);
    }
    Ok(keys)
}

/// The tasks that time is logged on: the ones in progress, in review, to do or done, with their project index.
fn work_pool(keys: &[String]) -> Vec<(String, usize)> {
    TASKS
        .iter()
        .zip(keys)
        .filter(|(row, _)| {
            matches!(
                row.4,
                TaskStatus::Todo | TaskStatus::InProgress | TaskStatus::InReview | TaskStatus::Done
            )
        })
        .map(|(row, key)| (key.clone(), row.0))
        .collect()
}

/// Six weeks of finished time entries on working days, several people a day, billable and not. Alice's first entry of each of
/// the last ten days is logged through MCP.
async fn write_time(
    db: &PgPool,
    team: &Team,
    clock: &Clock,
    pool: &[(String, usize)],
    alice_mcp: &Actor,
) -> Result<(), AppError> {
    if pool.is_empty() {
        return Err(AppError::Internal(
            "the demo has no task to log time on".to_owned(),
        ));
    }
    for days_back in 0..(WEEKS * 7) {
        let day = clock.day(-days_back);
        if matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            continue;
        }
        for (member, person) in STAFF.iter().enumerate() {
            // A day off for some people, so the weeks do not look alike.
            if (days_back * 3 + member as i64 * 5) % 9 == 4 {
                continue;
            }
            let entries = 1 + (days_back as usize + member) % 3;
            let mut cursor = 8 * 60 + 30 + 30 * (member as i64 % 2);
            for position in 0..entries {
                let minutes = MINUTES[(days_back as usize + member * 3 + position) % MINUTES.len()];
                let (task, project) =
                    &pool[(days_back as usize * 7 + member * 11 + position * 5) % pool.len()];
                let billable = *project != PLT && (days_back + position as i64) % 6 != 0;
                let note = if (days_back as usize + member + position).is_multiple_of(3) {
                    WORK_NOTES[(days_back as usize + position) % WORK_NOTES.len()]
                } else {
                    ""
                };
                let start = format!("{:02}:{:02}", cursor / 60, cursor % 60);
                let at = clock.at(-days_back, 17, 30);
                let input = CreateTimeEntry {
                    task: task.clone(),
                    date: day,
                    minutes,
                    start_time: Some(start),
                    note: Some(note.to_owned()),
                    billable: Some(billable),
                    user_id: None,
                };
                if member == ALICE && days_back < 10 && position == 0 {
                    time::log(db, alice_mcp, input, at).await?;
                    log_call(
                        db,
                        team.staff[ALICE],
                        "log_time",
                        json!({ "task": task, "date": day.to_string(), "minutes": minutes }),
                        at,
                    )
                    .await?;
                } else {
                    let actor = web_actor(team.staff[member], UserKind::Staff, person.role, None);
                    time::log(db, &actor, input, at).await?;
                }
                cursor += minutes + 10;
            }
        }
    }
    Ok(())
}

/// Writes the tickets of the demo: each one is made by its reporter, triaged, answered, and taken to its final status along the
/// thread of its kind; then the files, the draft of Claude and the read marks.
async fn write_tickets(
    db: &PgPool,
    data_dir: &std::path::Path,
    team: &Team,
    clock: &Clock,
    seated: &[Actor],
    jane_mcp: &Actor,
    alice_mcp: &Actor,
) -> Result<(), AppError> {
    let jane = seated[JANE].clone();
    for (index, row) in TICKETS.iter().enumerate() {
        let (
            client,
            reporter_index,
            kind,
            priority,
            project,
            title,
            description,
            status,
            age,
            staff,
            note,
            triaged_by_claude,
        ) = *row;
        let reporter_person = CLIENT_USERS[reporter_index];
        let reporter = web_actor(
            team.client_users[reporter_index],
            UserKind::Client,
            reporter_person.role,
            Some(team.clients[client]),
        );
        let made = clock.at(-age, 10, 0);
        let answer = tickets::create(
            db,
            &reporter,
            CreateTicket {
                client_id: None,
                reporter_id: None,
                kind,
                title: title.to_owned(),
                description: description.to_owned(),
                project: Some(PROJECTS[project].key.to_owned()),
                steps_to_reproduce: None,
                expected_behavior: None,
                actual_behavior: None,
                environment: None,
                priority: Some(priority),
                assistant_session_id: None,
            },
            made,
        )
        .await?;
        let key = ticket_key(answer)?;
        let assignee = &seated[staff];
        let assignee_id = team.staff[staff];
        let mut last = made;

        if status != TicketStatus::New {
            let triager = if triaged_by_claude {
                jane_mcp
            } else {
                assignee
            };
            let triage_at = made + Duration::hours(2);
            tickets::update(
                db,
                triager,
                &key,
                ticket_update(Some(TicketStatus::Triaged), Clearable::Set(assignee_id)),
                triage_at,
            )
            .await?;
            if triaged_by_claude {
                log_call(
                    db,
                    team.staff[JANE],
                    "update_ticket",
                    json!({ "key": key, "status": "triaged" }),
                    triage_at,
                )
                .await?;
            }
            let first_at = made + Duration::minutes(150);
            public_reply(
                db,
                assignee,
                &key,
                FIRST_REPLIES[index % FIRST_REPLIES.len()],
                first_at,
            )
            .await?;
            last = first_at;
        }

        let day_one = made + Duration::hours(23);
        match status {
            TicketStatus::New | TicketStatus::Triaged => {}
            TicketStatus::InProgress => {
                last = progress_thread(db, assignee, &reporter, &key, index, day_one, note).await?;
            }
            TicketStatus::WaitingClient => {
                tickets::update(
                    db,
                    assignee,
                    &key,
                    ticket_update(Some(TicketStatus::WaitingClient), Clearable::Keep),
                    day_one,
                )
                .await?;
                let ask_at = day_one + Duration::minutes(30);
                public_reply(
                    db,
                    assignee,
                    &key,
                    WAITING_REPLIES[index % WAITING_REPLIES.len()],
                    ask_at,
                )
                .await?;
                last = ask_at;
                if note {
                    last = internal_note(db, assignee, &key, index, day_one + Duration::hours(2))
                        .await?;
                }
            }
            TicketStatus::Resolved | TicketStatus::Closed => {
                progress_thread(db, assignee, &reporter, &key, index, day_one, note).await?;
                let resolve_at = made + Duration::hours(48);
                let final_at = resolve_at - Duration::minutes(15);
                public_reply(
                    db,
                    assignee,
                    &key,
                    RESOLVED_REPLIES[index % RESOLVED_REPLIES.len()],
                    final_at,
                )
                .await?;
                tickets::update(
                    db,
                    assignee,
                    &key,
                    ticket_update(Some(TicketStatus::Resolved), Clearable::Keep),
                    resolve_at,
                )
                .await?;
                last = resolve_at;
                if status == TicketStatus::Closed {
                    let closed_at = made + Duration::hours(72);
                    tickets::update(
                        db,
                        &reporter,
                        &key,
                        ticket_update(Some(TicketStatus::Closed), Clearable::Keep),
                        closed_at,
                    )
                    .await?;
                    last = closed_at;
                }
            }
            TicketStatus::Rejected => {
                let reject_at = day_one + Duration::hours(1);
                public_reply(
                    db,
                    assignee,
                    &key,
                    REJECT_REPLIES[index % REJECT_REPLIES.len()],
                    reject_at,
                )
                .await?;
                tickets::update(
                    db,
                    assignee,
                    &key,
                    ticket_update(Some(TicketStatus::Rejected), Clearable::Keep),
                    reject_at + Duration::minutes(5),
                )
                .await?;
                last = reject_at + Duration::minutes(5);
            }
        }

        if index == DRAFT_TICKET {
            let draft_at = made + Duration::hours(26);
            ticket_messages::add(
                db,
                jane_mcp,
                &key,
                CreateTicketMessage {
                    body: CLAUDE_DRAFT.to_owned(),
                    visibility: Some(MessageVisibility::Public),
                    draft: Some(true),
                    solution: None,
                },
                draft_at,
            )
            .await?;
            log_call(
                db,
                team.staff[JANE],
                "reply_to_ticket",
                json!({ "key": key, "draft": true }),
                draft_at,
            )
            .await?;
            let note_at = made + Duration::hours(27);
            ticket_messages::add(
                db,
                alice_mcp,
                &key,
                CreateTicketMessage {
                    body: CLAUDE_NOTE.to_owned(),
                    visibility: Some(MessageVisibility::Internal),
                    draft: None,
                    solution: None,
                },
                note_at,
            )
            .await?;
            log_call(
                db,
                team.staff[ALICE],
                "add_ticket_note",
                json!({ "key": key }),
                note_at,
            )
            .await?;
        }

        if SCREENSHOT_TICKETS.contains(&index) || index == LOG_TICKET {
            let file_at = made + Duration::minutes(5);
            let (file_name, bytes) = if index == LOG_TICKET {
                let day = clock.day(-age);
                let log = format!(
                    "{day} 09:00:01 recordatorio SMS cita 1042 enviado a las 10:00 (hora UTC)\n\
                     {day} 09:00:02 recordatorio SMS cita 1043 enviado a las 10:00 (hora UTC)\n"
                );
                ("registro-recordatorios.txt".to_owned(), log.into_bytes())
            } else {
                ("captura-factura.png".to_owned(), SEED_PNG.to_vec())
            };
            attachments::upload(
                db,
                data_dir,
                &reporter,
                &key,
                None,
                Some(UploadedFile { file_name, bytes }),
                file_at,
            )
            .await?;
        }

        // Unread marks: staff have read some tickets to their last message; the reporter of others has not read the answer.
        if index.is_multiple_of(3) {
            tickets::mark_read(db, &jane, &key, last + Duration::minutes(1)).await?;
        }
        if index % 4 == 2 {
            tickets::mark_read(db, &reporter, &key, last + Duration::minutes(1)).await?;
        }
    }
    Ok(())
}

/// The status and assignee changes of a ticket in progress with the first reply after triage: the progress reply, a follow-up of
/// the client and an internal note. Returns the instant of the last message.
async fn progress_thread(
    db: &PgPool,
    assignee: &Actor,
    reporter: &Actor,
    key: &str,
    index: usize,
    at: DateTime<Utc>,
    note: bool,
) -> Result<DateTime<Utc>, AppError> {
    tickets::update(
        db,
        assignee,
        key,
        ticket_update(Some(TicketStatus::InProgress), Clearable::Keep),
        at,
    )
    .await?;
    let reply_at = at + Duration::hours(1);
    public_reply(
        db,
        assignee,
        key,
        PROGRESS_REPLIES[index % PROGRESS_REPLIES.len()],
        reply_at,
    )
    .await?;
    let follow_at = at + Duration::hours(5);
    ticket_messages::add(
        db,
        reporter,
        key,
        CreateTicketMessage {
            body: FOLLOW_UPS[index % FOLLOW_UPS.len()].to_owned(),
            visibility: None,
            draft: None,
            solution: None,
        },
        follow_at,
    )
    .await?;
    let mut last = follow_at;
    if note {
        last = internal_note(db, assignee, key, index, at + Duration::hours(2)).await?;
    }
    Ok(last)
}

/// A public reply of staff, written as the ticket's handler.
async fn public_reply(
    db: &PgPool,
    author: &Actor,
    key: &str,
    body: &str,
    at: DateTime<Utc>,
) -> Result<(), AppError> {
    ticket_messages::add(
        db,
        author,
        key,
        CreateTicketMessage {
            body: body.to_owned(),
            visibility: Some(MessageVisibility::Public),
            draft: None,
            solution: None,
        },
        at,
    )
    .await
    .map(|_| ())
}

/// An internal note of staff, visible to the team only. Returns its instant.
async fn internal_note(
    db: &PgPool,
    author: &Actor,
    key: &str,
    index: usize,
    at: DateTime<Utc>,
) -> Result<DateTime<Utc>, AppError> {
    ticket_messages::add(
        db,
        author,
        key,
        CreateTicketMessage {
            body: NOTES[index % NOTES.len()].to_owned(),
            visibility: Some(MessageVisibility::Internal),
            draft: None,
            solution: None,
        },
        at,
    )
    .await
    .map(|_| at)
}

/// A ticket update that names only a status and an assignee. Every other field is kept.
fn ticket_update(status: Option<TicketStatus>, assignee: Clearable<Uuid>) -> UpdateTicket {
    UpdateTicket {
        status,
        priority: None,
        kind: None,
        title: None,
        description: None,
        steps_to_reproduce: None,
        expected_behavior: None,
        actual_behavior: None,
        environment: None,
        project: Clearable::Keep,
        assignee_id: assignee,
    }
}

/// The key of a ticket answer, whichever view of the ticket the caller is.
fn ticket_key(answer: TicketAnswer) -> Result<String, AppError> {
    match answer {
        TicketAnswer::Staff(detail) => Ok(detail.ticket.key),
        TicketAnswer::Client(detail) => Ok(detail.key),
    }
}

/// The rows of the demo, counted with plain SQL after the writes.
pub async fn demo_counts(db: &PgPool) -> Result<DemoCounts, AppError> {
    async fn count(db: &PgPool, sql: &'static str) -> Result<i64, AppError> {
        Ok(sqlx::query_scalar(sql).fetch_one(db).await?)
    }
    Ok(DemoCounts {
        clients: count(db, "SELECT count(*) FROM clients").await?,
        users: count(db, "SELECT count(*) FROM users").await?,
        projects: count(db, "SELECT count(*) FROM projects").await?,
        tasks: count(db, "SELECT count(*) FROM tasks").await?,
        task_comments: count(db, "SELECT count(*) FROM task_comments").await?,
        time_entries: count(db, "SELECT count(*) FROM time_entries").await?,
        tickets: count(db, "SELECT count(*) FROM tickets").await?,
        ticket_messages: count(db, "SELECT count(*) FROM ticket_messages").await?,
        drafts: count(
            db,
            "SELECT count(*) FROM ticket_messages WHERE state = 'draft'",
        )
        .await?,
        attachments: count(db, "SELECT count(*) FROM attachments").await?,
        mcp_calls: count(db, "SELECT count(*) FROM mcp_calls").await?,
        api_tokens: count(db, "SELECT count(*) FROM api_tokens").await?,
        activity: count(db, "SELECT count(*) FROM activity").await?,
    })
}
