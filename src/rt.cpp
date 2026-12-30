#include "rt.hpp"
#include "rt/src/bridge.rs.h"
#include <QAbstractListModel>
#include <QClipboard>
#include <QDirIterator>
#include <QFileInfo>
#include <QFileSystemWatcher>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QKeySequence>
#include <QMutex>
#include <QJSEngine>
#include <QJSValue>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPointer>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlExpression>
#include <QQmlPropertyMap>
#include <QQuickItem>
#include <QQuickWindow>
#include <QScopeGuard>
#include <QSurfaceFormat>
#include <QTimer>
#include <memory>

// What QTest itself uses to press keys and buttons.
Q_GUI_EXPORT void qt_handleKeyEvent(QWindow *, QEvent::Type, int, Qt::KeyboardModifiers, const QString & = QString(), bool = false, ushort = 1);
Q_GUI_EXPORT void qt_handleMouseEvent(QWindow *, const QPointF &, const QPointF &, Qt::MouseButtons, Qt::MouseButton, QEvent::Type, Qt::KeyboardModifiers, int);
Q_GUI_EXPORT void qt_handleWheelEvent(QWindow *, const QPointF &, const QPointF &, QPoint, QPoint, Qt::KeyboardModifiers, Qt::ScrollPhase);

namespace {
QString text(rust::Str s) {
  return QString::fromUtf8(s.data(), qsizetype(s.size()));
}
QQmlPropertyMap *map(QObject *of) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
  return QQmlPropertyMap::create(of);
#else
  return new QQmlPropertyMap(of);
#endif
}
// Qt reads only whole documents, so a value travels inside a list.
QVariant decode(const QString &json) {
  return QJsonDocument::fromJson('[' + json.toUtf8() + ']').array().at(0).toVariant();
}
QByteArray encode(const QVariant &value) {
  auto v = value;
  if (v.canConvert<QJSValue>())
    v = v.value<QJSValue>().toVariant();
  const auto all = QJsonDocument(QJsonArray{QJsonValue::fromVariant(v)}).toJson(QJsonDocument::Compact);
  return all.mid(1, all.size() - 2);
}
rust::Str lend(const QByteArray &b) {
  return rust::Str(b.constData(), size_t(b.size()));
}
}

// A list of objects. Rows keep their delegates when the list changes around
// them, as long as their key stays the same.
class List : public QAbstractListModel {
  Q_OBJECT
  Q_PROPERTY(int count READ count NOTIFY countChanged)
  QList<QVariantMap> rows;
  QHash<int, QByteArray> roles;
  QString key;

public:
  using QAbstractListModel::QAbstractListModel;
  int count() const { return int(rows.size()); }
  int rowCount(const QModelIndex &parent = {}) const override {
    return parent.isValid() ? 0 : count();
  }
  QHash<int, QByteArray> roleNames() const override { return roles; }
  QVariant data(const QModelIndex &at, int role) const override {
    if (!at.isValid() || at.row() >= count())
      return {};
    return rows.at(at.row()).value(QString::fromUtf8(roles.value(role)));
  }
  Q_INVOKABLE QVariantMap get(int row) const { return rows.value(row); }

  void set(const QString &by, const QVariantList &values) {
    const int before = count();
    QList<QVariantMap> next;
    QSet<QByteArray> known(roles.cbegin(), roles.cend());
    bool wider = false, keyed = !by.isEmpty();
    QSet<QString> keys;
    for (const auto &v : values) {
      next.append(v.toMap());
      for (auto it = next.last().cbegin(); it != next.last().cend(); ++it)
        if (!known.contains(it.key().toUtf8())) {
          known.insert(it.key().toUtf8());
          roles.insert(Qt::UserRole + 1 + int(roles.size()), it.key().toUtf8());
          wider = true;
        }
      const auto id = next.last().value(by).toString();
      keyed = keyed && !id.isEmpty() && !keys.contains(id);
      keys.insert(id);
    }
    // Views ask for the roles once, and moves cost more than they save when
    // nearly everything is new.
    if (wider || !keyed || key != by || rows.isEmpty() || next.isEmpty() || next.size() > 5000) {
      beginResetModel();
      rows = next;
      key = by;
      endResetModel();
    } else {
      for (int i = count() - 1; i >= 0; --i)
        if (!keys.contains(rows.at(i).value(key).toString())) {
          beginRemoveRows({}, i, i);
          rows.removeAt(i);
          endRemoveRows();
        }
      for (int i = 0; i < next.size(); ++i) {
        const auto id = next.at(i).value(key).toString();
        int at = i;
        while (at < count() && rows.at(at).value(key).toString() != id)
          ++at;
        if (at == count()) {
          beginInsertRows({}, i, i);
          rows.insert(i, next.at(i));
          endInsertRows();
          continue;
        }
        if (at != i) {
          beginMoveRows({}, at, at, {}, i);
          rows.move(at, i);
          endMoveRows();
        }
        if (rows.at(i) != next.at(i)) {
          rows[i] = next.at(i);
          emit dataChanged(index(i), index(i));
        }
      }
    }
    if (count() != before)
      emit countChanged();
  }
signals:
  void countChanged();
};

// Files somebody else may write. Most programs replace a file rather than write
// into it, so its folder is watched as well.
class Follow : public QObject {
  Q_OBJECT
  QFileSystemWatcher watch;
  QTimer settle;
  QHash<QString, QString> was;

  static QString stamp(const QString &path) {
    const QFileInfo f(path);
    return f.exists() ? QString("%1 %2").arg(f.lastModified().toMSecsSinceEpoch()).arg(f.isDir() ? 0 : f.size()) : QString();
  }
  void arm() {
    QSet<QString> all;
    for (auto it = was.cbegin(); it != was.cend(); ++it) {
      QFileInfo at(it.key());
      if (at.exists())
        all.insert(it.key());
      // The nearest folder there is: the others may be made later.
      do
        at = QFileInfo(at.absolutePath());
      while (!at.exists() && !at.isRoot());
      all.insert(at.absoluteFilePath());
    }
    const auto files = watch.files() + watch.directories();
    const QSet<QString> now(files.cbegin(), files.cend());
    if (const auto gone = now - all; !gone.isEmpty())
      watch.removePaths(gone.values());
    if (const auto fresh = all - now; !fresh.isEmpty())
      watch.addPaths(fresh.values());
  }

public:
  Follow() {
    settle.setSingleShot(true);
    settle.setInterval(60);
    connect(&watch, &QFileSystemWatcher::fileChanged, &settle, qOverload<>(&QTimer::start));
    connect(&watch, &QFileSystemWatcher::directoryChanged, &settle, qOverload<>(&QTimer::start));
    connect(&settle, &QTimer::timeout, this, [this] {
      arm();
      for (auto it = was.begin(); it != was.end(); ++it)
        if (const auto now = stamp(it.key()); now != it.value()) {
          it.value() = now;
          const auto path = it.key().toUtf8();
          rt::changed(lend(path));
        }
    });
  }
  void set(const QStringList &paths) {
    QHash<QString, QString> next;
    for (const auto &p : paths)
      next.insert(p, was.contains(p) ? was.value(p) : stamp(p));
    was = next;
    arm();
    settle.start(); // for what happened before it was watched
  }
};

// `hand` in RT_SCRIPT: what a person would do. An item, or its objectName.
class Hand : public QObject {
  Q_OBJECT
  QQuickWindow *const window;
  int clock = 1000;

  QPointF place(const QVariant &what, const QVariant &x, const QVariant &y) {
    const auto item = what.value<QObject *>() ? qobject_cast<QQuickItem *>(what.value<QObject *>()) : find(what.toString());
    if (!item) {
      qCritical() << "RT_SCRIPT: nothing here is called" << what.toString();
      return {};
    }
    const auto at = item->mapToScene({x.isValid() ? x.toReal() : item->width() / 2, y.isValid() ? y.toReal() : item->height() / 2});
    if (!QRectF({}, window->size()).contains(at))
      qCritical() << "RT_SCRIPT: out of sight:" << (item->objectName().isEmpty() ? item->metaObject()->className() : item->objectName());
    return at;
  }
  void mouse(QPointF at, QEvent::Type type, Qt::MouseButton button, Qt::MouseButtons held) {
    qt_handleMouseEvent(window, at, window->mapToGlobal(at), held, button, type, Qt::NoModifier, clock += 10);
  }
  static QQuickItem *search(QQuickItem *in, const QString &name) {
    if (!in->isVisible())
      return nullptr;
    if (in->objectName() == name)
      return in;
    for (auto child : in->childItems())
      if (auto hit = search(child, name))
        return hit;
    return nullptr;
  }

public:
  explicit Hand(QQuickWindow *w) : QObject(w), window(w) {}
  Q_INVOKABLE QQuickItem *find(const QString &name) { return search(window->contentItem(), name); }
  Q_INVOKABLE void over(const QVariant &what, const QVariant &x = {}, const QVariant &y = {}) {
    mouse(place(what, x, y), QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
  }
  Q_INVOKABLE void tap(const QVariant &what, const QVariant &x = {}, const QVariant &y = {}, const QString &button = "left") {
    const auto at = place(what, x, y);
    const auto b = button == "right" ? Qt::RightButton : button == "middle" ? Qt::MiddleButton : Qt::LeftButton;
    clock += 1000; // or two of them are a double click
    mouse(at, QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
    mouse(at, QEvent::MouseButtonPress, b, b);
    mouse(at, QEvent::MouseButtonRelease, b, Qt::NoButton);
  }
  // From the middle of it, by so many pixels.
  Q_INVOKABLE void drag(const QVariant &what, qreal dx, qreal dy) {
    const auto at = place(what, {}, {});
    clock += 1000;
    mouse(at, QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
    mouse(at, QEvent::MouseButtonPress, Qt::LeftButton, Qt::LeftButton);
    for (int i = 1; i <= 10; ++i)
      mouse(at + QPointF(dx, dy) * i / 10, QEvent::MouseMove, Qt::NoButton, Qt::LeftButton);
    mouse(at + QPointF(dx, dy), QEvent::MouseButtonRelease, Qt::LeftButton, Qt::NoButton);
  }
  Q_INVOKABLE void wheel(const QVariant &what, int notches) {
    const auto at = place(what, {}, {});
    qt_handleWheelEvent(window, at, window->mapToGlobal(at), {}, {0, notches * 120}, Qt::NoModifier, Qt::NoScrollPhase);
  }
  // "Ctrl+Z", "Return" or "Down".
  Q_INVOKABLE void key(const QString &name) {
    const auto keys = QKeySequence::fromString(name);
    if (keys.isEmpty()) {
      qCritical() << "RT_SCRIPT: no such key" << name;
      return;
    }
    const auto k = keys[0].key();
    const auto mods = keys[0].keyboardModifiers();
    const auto words = !(mods & ~Qt::ShiftModifier) && k < 0x100 ? QString(QChar(char16_t(k))).toLower() : QString();
    qt_handleKeyEvent(window, QEvent::KeyPress, k, mods, words);
    qt_handleKeyEvent(window, QEvent::KeyRelease, k, mods, words);
  }
  Q_INVOKABLE void type(const QString &words) {
    for (const auto c : words) {
      const int k = c.toUpper().unicode();
      qt_handleKeyEvent(window, QEvent::KeyPress, k, Qt::NoModifier, QString(c));
      qt_handleKeyEvent(window, QEvent::KeyRelease, k, Qt::NoModifier, QString(c));
    }
  }
  Q_INVOKABLE bool shot(const QString &file) {
    const bool good = window->grabWindow().save(file, "PNG");
    if (!good)
      qCritical() << "Could not save" << file;
    return good;
  }
};

// `Rt` in QML.
class Rt : public QObject {
  Q_OBJECT
  Q_PROPERTY(QQmlPropertyMap *state READ state CONSTANT)
  Q_PROPERTY(QQmlPropertyMap *lists READ lists CONSTANT)
  QQmlPropertyMap &values = *map(this), &models = *map(this);
  QHash<quint64, QJSValue> waiting;
  quint64 last = 0;
  Follow follow;

public:
  QQmlApplicationEngine *engine = nullptr;
  Rt() {
    connect(&values, &QQmlPropertyMap::valueChanged, this,
            [](const QString &name, const QVariant &value) {
              const auto n = name.toUtf8(), v = encode(value);
              rt::written(lend(n), lend(v));
            });
  }
  QQmlPropertyMap *state() { return &values; }
  QQmlPropertyMap *lists() { return &models; }

  // Answers a promise, so that the window never waits for Rust.
  Q_INVOKABLE QJSValue call(const QString &name, const QVariant &args = {}) {
    auto held = engine->evaluate("(() => { const p = {}; p.promise = new Promise((yes, no) => { p.yes = yes; p.no = no }); return p })()");
    waiting.insert(++last, held);
    const auto n = name.toUtf8(), a = encode(args);
    rt::called(last, lend(n), lend(a));
    return held.property("promise");
  }
  Q_INVOKABLE void copy(const QString &words) {
    QGuiApplication::clipboard()->setText(words);
  }

  void take(const QString &what, const QString &name, const QString &json) {
    const auto value = decode(json);
    if (what == "state") {
      values.insert(name, value);
    } else if (what == "list") {
      const auto parts = value.toList();
      auto model = models.value(name).value<List *>();
      if (!model) {
        model = new List(this);
        models.insert(name, QVariant::fromValue(model));
      }
      model->set(parts.value(0).toString(), parts.value(1).toList());
    } else if (what == "event") {
      emit said(name, value);
    } else if (what == "yes" || what == "no") {
      auto held = waiting.take(name.toULongLong());
      if (held.isObject())
        held.property(what).call({what == "yes" ? engine->toScriptValue(value)
                                                : engine->newErrorObject(QJSValue::GenericError, value.toString())});
    } else if (what == "follow") {
      follow.set(value.toStringList());
    } else if (what == "raise") {
      if (const auto w = qobject_cast<QQuickWindow *>(engine->rootObjects().value(engine->rootObjects().size() - 1))) {
        // Qt takes it from there when it asks for the focus.
        if (const auto token = value.toString().toUtf8(); !token.isEmpty())
          qputenv("XDG_ACTIVATION_TOKEN", token);
        if (w->visibility() == QWindow::Minimized)
          w->showNormal();
        w->show();
        w->raise();
        w->requestActivate();
      }
    } else if (what == "quit") {
      QCoreApplication::exit(value.toInt());
    }
  }
signals:
  void said(const QString &name, const QVariant &data);
};
#include "rt.moc"

static QPointer<Rt> live;
// While the application goes, a thread may still have something to say.
static QMutex gate;
static bool open = false;

namespace rt {
// From any thread. The application outlives the event; the receiver is looked
// for only on its own thread. Posted in order, taken in order.
void post(rust::Str what, rust::Str name, rust::Str value) {
  const QMutexLocker held(&gate);
  if (!open)
    return;
  QMetaObject::invokeMethod(
      QCoreApplication::instance(), [w = text(what), n = text(name), v = text(value)] { if (live) live->take(w, n, v); },
      Qt::QueuedConnection);
}

int launch(rust::Str input) {
  const auto o = QJsonDocument::fromJson(QByteArray(input.data(), qsizetype(input.size()))).object();
  // Mistakes in QML belong where the program's own go, not only in the journal.
  if (!qEnvironmentVariableIsSet("QT_FORCE_STDERR_LOGGING"))
    qputenv("QT_FORCE_STDERR_LOGGING", "1");
  // Rust gets the user's words; Qt only needs a name. It keeps both for as long as it runs.
  static QByteArray program = o["id"].toString().toUtf8();
  static int argc = 1;
  static char *argv[] = {program.data(), nullptr};
  // Some drivers offer 16 bits first, and dark gradients fall into steps.
  auto format = QSurfaceFormat::defaultFormat();
  format.setRedBufferSize(8);
  format.setGreenBufferSize(8);
  format.setBlueBufferSize(8);
  format.setDepthBufferSize(24);
  format.setStencilBufferSize(8);
  QSurfaceFormat::setDefaultFormat(format);
  QGuiApplication app(argc, argv);
  app.setApplicationName(o["id"].toString());
  app.setApplicationDisplayName(o["title"].toString());
  app.setDesktopFileName(o["id"].toString());
  for (QDirIterator it(":/", {"*.ttf", "*.otf"}, QDir::Files, QDirIterator::Subdirectories); it.hasNext();)
    QFontDatabase::addApplicationFont(it.next());
  const auto icon = o["icon"].toString();
  if (!icon.isEmpty())
    app.setWindowIcon(QIcon(":/" + icon));

  {
    const QMutexLocker held(&gate);
    open = true;
  }
  const auto shut = qScopeGuard([] {
    const QMutexLocker held(&gate);
    open = false;
  });
  int code = 1;
  {
    Rt native;
    live = &native;
    for (const auto &first : o["first"].toArray()) {
      const auto f = first.toArray();
      native.take(f[0].toString(), f[1].toString(), f[2].toString());
    }
    rt::ready(); // threads may speak from now on; it waits in the queue
    QQmlApplicationEngine engine;
    native.engine = &engine;
    QJSEngine::setObjectOwnership(&native, QJSEngine::CppOwnership);
    qmlRegisterSingletonInstance("Rt", 1, 0, "Rt", &native);
    // The `qml` folder beside the others it may import from.
    const auto folder = o["folder"].toString(), around = QFileInfo(folder).path();
    const auto main = folder.isEmpty() ? QUrl("qrc:/qml/Main.qml") : QUrl::fromLocalFile(folder + "/Main.qml");
    const auto window = [&engine] {
      return engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().last());
    };
    engine.load(main);
    if (engine.rootObjects().isEmpty() && folder.isEmpty())
      return 1;

    // While it is being written: what is saved is what is shown.
    QFileSystemWatcher watch;
    QTimer settle;
    if (!folder.isEmpty()) {
      app.setQuitOnLastWindowClosed(false);
      const auto look = [&watch, around] {
        for (QDirIterator it(around, QDir::AllEntries | QDir::NoDotAndDotDot, QDirIterator::Subdirectories | QDirIterator::FollowSymlinks); it.hasNext();)
          watch.addPath(it.next());
      };
      const auto closed = [&app, window] {
        if (auto w = window())
          QObject::connect(w, &QQuickWindow::closing, &app, [] { QCoreApplication::quit(); });
      };
      look();
      closed();
      settle.setSingleShot(true);
      settle.setInterval(80); // editors write in several steps
      QObject::connect(&watch, &QFileSystemWatcher::fileChanged, &settle, qOverload<>(&QTimer::start));
      QObject::connect(&watch, &QFileSystemWatcher::directoryChanged, &settle, qOverload<>(&QTimer::start));
      QObject::connect(&settle, &QTimer::timeout, &engine, [&, look, closed] {
        look();
        const auto old = engine.rootObjects();
        const auto was = window();
        const auto place = was ? was->geometry() : QRect();
        engine.clearComponentCache();
        engine.load(main);
        if (engine.rootObjects().size() == old.size())
          return; // it has a mistake: keep what worked
        if (window() && place.isValid())
          window()->setGeometry(place);
        closed();
        for (auto gone : old)
          delete gone;
        qInfo() << "Rt: loaded again";
      });
    }

    // For tests: lines of script in the window, one after another, then a
    // picture of it.
    int wait = o["wait"].toInt(1500);
    const auto script = o["script"].toString().split('\n', Qt::SkipEmptyParts);
    const auto shot = o["shot"].toString();
    std::unique_ptr<Hand> hand(window() && !script.isEmpty() ? new Hand(window()) : nullptr);
    if (hand)
      engine.rootContext()->setContextProperty("hand", hand.get());
    for (int i = 0, at = wait / 2; hand && i < script.size(); ++i, at += o["step"].toInt()) {
      // Precise: from 20 s on, other timers go by whole seconds and lines run together.
      QTimer::singleShot(at, Qt::PreciseTimer, &engine, [&engine, window, line = script[i]] {
        if (!window())
          return;
        QQmlExpression e(engine.contextForObject(window()), window(), line);
        e.evaluate();
        if (e.hasError())
          qCritical() << e.error();
      });
      wait += i ? o["step"].toInt() : 0;
    }
    if (!shot.isEmpty())
      QTimer::singleShot(wait, Qt::PreciseTimer, &engine, [window, shot] {
        const bool good = window() && window()->grabWindow().save(shot, "PNG");
        if (!good)
          qCritical() << "Could not save" << shot;
        QCoreApplication::exit(good ? 0 : 1);
      });
    code = app.exec();
    live = nullptr;
  }
  return code;
}
}
