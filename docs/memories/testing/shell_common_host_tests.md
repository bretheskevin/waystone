# shell-common host tests

`shell-common/tests/test_*.cpp` are standalone host programs (plain `assert`, FFI and `net.h` calls stubbed inside the test file). No CI job runs them: each file's header comment holds its exact `g++ -std=c++11 -fno-exceptions -fno-rtti ...` build line; run it in a throwaway `gcc` container. Keep shell-common code C++11 (the 3DS Makefile builds it with `-std=c++11`; Switch uses c++17).
