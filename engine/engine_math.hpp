#pragma once

#include <cassert>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <type_traits>

template <typename T, std::size_t N> struct vec;

template <typename T> struct vec<T, 2> {
  T x{}, y{};

  constexpr T &operator[](std::size_t i) {
    assert(i < 2);
    return i == 0 ? x : y;
  }

  constexpr const T &operator[](std::size_t i) const {
    assert(i < 2);
    return i == 0 ? x : y;
  }
};

template <typename T> struct vec<T, 3> {
  T x{}, y{}, z{};

  constexpr T &operator[](std::size_t i) {
    assert(i < 3);
    return i == 0 ? x : i == 1 ? y : z;
  }

  constexpr const T &operator[](std::size_t i) const {
    assert(i < 3);
    return i == 0 ? x : i == 1 ? y : z;
  }
};

template <typename T> struct vec<T, 4> {
  T x{}, y{}, z{}, w{};

  constexpr T &operator[](std::size_t i) {
    assert(i < 4);
    return i == 0 ? x : i == 1 ? y : i == 2 ? z : w;
  }

  constexpr const T &operator[](std::size_t i) const {
    assert(i < 4);
    return i == 0 ? x : i == 1 ? y : i == 2 ? z : w;
  }
};

template <typename T> using vec2 = vec<T, 2>;
template <typename T> using vec3 = vec<T, 3>;
template <typename T> using vec4 = vec<T, 4>;

template <typename T, std::size_t N>
constexpr vec<T, N> operator+(vec<T, N> a, const vec<T, N> &b) {
  for (std::size_t i = 0; i < N; ++i)
    a[i] += b[i];

  return a;
}

template <typename T, std::size_t N>
constexpr vec<T, N> operator-(vec<T, N> a, const vec<T, N> &b) {
  for (std::size_t i = 0; i < N; ++i)
    a[i] -= b[i];

  return a;
}

template <typename T, std::size_t N>
constexpr vec<T, N> operator*(vec<T, N> v, std::type_identity_t<T> scalar) {
  for (std::size_t i = 0; i < N; ++i)
    v[i] *= scalar;

  return v;
}

template <typename T, std::size_t N>
constexpr vec<T, N> operator*(std::type_identity_t<T> scalar, vec<T, N> v) {
  return v * scalar;
}

template <typename T, std::size_t N>
constexpr vec<T, N> operator/(vec<T, N> v, std::type_identity_t<T> scalar) {
  for (std::size_t i = 0; i < N; ++i)
    v[i] /= scalar;

  return v;
}

template <typename T, std::size_t N>
constexpr T dot(const vec<T, N> &a, const vec<T, N> &b) {
  T result{};

  for (std::size_t i = 0; i < N; ++i)
    result += a[i] * b[i];

  return result;
}

template <typename T>
constexpr vec3<T> cross(const vec3<T> &a, const vec3<T> &b) {
  return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x};
}

template <std::floating_point T, std::size_t N> T length(const vec<T, N> &v) {
  return std::sqrt(dot(v, v));
}

template <std::floating_point T, std::size_t N>
vec<T, N> normalize(vec<T, N> v) {
  T magnitude = length(v);

  return magnitude > T{} ? v / magnitude : vec<T, N>{};
}

template <typename T, std::size_t N> struct mat {
  vec<T, N> columns[N]{};

  constexpr vec<T, N> &operator[](std::size_t column) {
    return columns[column];
  }

  constexpr const vec<T, N> &operator[](std::size_t column) const {
    return columns[column];
  }

  static constexpr mat identity() {
    mat result{};

    for (std::size_t i = 0; i < N; ++i)
      result[i][i] = T{1};

    return result;
  }
};

template <typename T> using mat3 = mat<T, 3>;
template <typename T> using mat4 = mat<T, 4>;

template <typename T, std::size_t N>
constexpr vec<T, N> operator*(const mat<T, N> &m, const vec<T, N> &v) {
  vec<T, N> result{};

  for (std::size_t column = 0; column < N; ++column)
    result = result + m[column] * v[column];

  return result;
}

template <typename T, std::size_t N>
constexpr mat<T, N> operator*(const mat<T, N> &a, const mat<T, N> &b) {
  mat<T, N> result{};

  for (std::size_t column = 0; column < N; ++column)
    result[column] = a * b[column];

  return result;
}
