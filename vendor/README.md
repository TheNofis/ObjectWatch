# TNEngine

Снимок версии 0.2.0 из коммита `28f90aeaf6e16e545122c08b341dcff3b4c68f56` подготовлен функцией `vendor_engine` из `tools/new_app.py`. Для сборки ObjectWatch достаточно этого репозитория.

Для обновления запустите в корне движка `python3 tools/new_app.py ../ow-snapshot --vendor-engine`. Замените каталог `vendor/tnengine` копией из нового проекта. Сверьте версии tnengine, gpui и gpui-component с манифестом снимка, обновите Cargo.lock и запишите хеш коммита движка в этот файл. Прямая зависимость gpui-component включает грамматики редактора.
