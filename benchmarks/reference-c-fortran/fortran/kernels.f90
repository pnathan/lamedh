! Reference Fortran implementations of the numeric lamedh benchmark kernels
! (same algorithms and sizes as ../c/kernels.c). No cons-cell kernels: Fortran
! has no natural list type, so lists/msort are C/Rust only.
! Usage: kernels KERNEL REPS [setup-only] -> prints "KERNEL RESULT MEDIAN_NS MIN_NS".
module sizes
  use iso_fortran_env, only: int64, real64, real32
  implicit none
  ! volatile so no compiler can fold the sizes into the kernels
  integer(int64), volatile :: v_fib = 32, v_ackm = 3, v_ackn = 8, v_tsum = 10000000, &
       v_sieve = 1000000, v_sieve_reps = 3, v_prefix = 1000000, v_prefix_reps = 3, &
       v_mandel = 300, v_vec = 65536, v_vec_reps = 100
end module sizes

module kern
  use iso_fortran_env, only: int64, real64, real32
  implicit none
contains
  recursive integer(int64) function fib(n) result(r)
    integer(int64), value :: n
    if (n < 2) then
      r = n
    else
      r = fib(n - 1) + fib(n - 2)
    end if
  end function fib

  recursive integer(int64) function ack(m, n) result(r)
    integer(int64), value :: m, n
    if (m == 0) then
      r = n + 1
    else if (n == 0) then
      r = ack(m - 1, 1_int64)
    else
      r = ack(m - 1, ack(m, n - 1))
    end if
  end function ack

  recursive integer(int64) function tsum(n, acc) result(r)
    integer(int64), value :: n, acc
    if (n == 0) then
      r = acc
    else
      r = tsum(n - 1, acc + n)
    end if
  end function tsum

  integer(int64) function sieve(n) result(c)
    integer(int64), value :: n
    integer(int64), allocatable :: a(:)
    integer(int64) :: lim, i, j, k
    lim = n + 1
    allocate (a(0:lim - 1))
    do k = 0, lim - 1
      a(k) = 0
    end do
    c = 0
    do i = 2, lim - 1
      if (a(i) == 0) then
        c = c + 1
        j = i * i
        do while (j < lim)
          a(j) = 1
          j = j + i
        end do
      end if
    end do
    deallocate (a)
  end function sieve

  integer(int64) function prefix_run(n, reps) result(tot)
    integer(int64), value :: n, reps
    integer(int64), allocatable :: a(:)
    integer(int64) :: i, r
    allocate (a(0:n - 1))
    tot = 0
    do r = 0, reps - 1
      do i = 0, n - 1
        a(i) = mod((i + r) * 7, 13_int64)
      end do
      do i = 1, n - 1
        a(i) = a(i) + a(i - 1)
      end do
      tot = tot + a(n - 1)
    end do
    deallocate (a)
  end function prefix_run

  integer(int64) function mandel_iter(cx, cy) result(i)
    real(real64), value :: cx, cy
    real(real64) :: zx, zy, tx
    zx = 0; zy = 0; i = 0
    do while (i < 100)
      if (.not. (zx * zx + zy * zy < 4.0_real64)) exit
      tx = zx * zx - zy * zy + cx
      zy = 2.0_real64 * (zx * zy) + cy
      zx = tx
      i = i + 1
    end do
  end function mandel_iter

  integer(int64) function mandel_run(n) result(c)
    integer(int64), value :: n
    integer(int64) :: x, y
    real(real64) :: fn
    fn = real(n, real64)
    c = 0
    do y = 0, n - 1
      do x = 0, n - 1
        if (mandel_iter(2.5_real64 * (real(x, real64) / fn) - 2.0_real64, &
                        2.5_real64 * (real(y, real64) / fn) - 1.25_real64) == 100) c = c + 1
      end do
    end do
  end function mandel_run

  real(real64) function dot64(a, b, n, reps) result(s)
    integer(int64), value :: n, reps
    real(real64), intent(in) :: a(0:n - 1), b(0:n - 1)
    integer(int64) :: r, i
    s = 0
    do r = 1, reps
      do i = 0, n - 1
        s = s + a(i) * b(i)
      end do
    end do
  end function dot64

  real(real32) function dot32(a, b, n, reps) result(s)
    integer(int64), value :: n, reps
    real(real32), intent(in) :: a(0:n - 1), b(0:n - 1)
    integer(int64) :: r, i
    s = 0
    do r = 1, reps
      do i = 0, n - 1
        s = s + a(i) * b(i)
      end do
    end do
  end function dot32

  ! One streaming pass per call (see c/kernels.c on loop interchange).
  subroutine saxpy64_pass(y, x, k, n)
    !dir$ attributes noinline :: saxpy64_pass
    !GCC$ ATTRIBUTES noinline :: saxpy64_pass
    integer(int64), value :: n
    real(real64), value :: k
    real(real64), intent(inout) :: y(0:n - 1)
    real(real64), intent(in) :: x(0:n - 1)
    integer(int64) :: i
    do i = 0, n - 1
      y(i) = k * x(i) + y(i)
    end do
  end subroutine saxpy64_pass

  real(real64) function saxpy64(y, x, k, n, reps) result(c)
    integer(int64), value :: n, reps
    real(real64), value :: k
    real(real64), intent(inout) :: y(0:n - 1)
    real(real64), intent(in) :: x(0:n - 1)
    integer(int64) :: r
    do r = 1, reps
      call saxpy64_pass(y, x, k, n)
    end do
    c = y(7) + y(n / 2) + y(n - 1)
  end function saxpy64

  ! One streaming pass per call (see c/kernels.c on loop interchange).
  subroutine saxpy32_pass(y, x, k, n)
    !dir$ attributes noinline :: saxpy32_pass
    !GCC$ ATTRIBUTES noinline :: saxpy32_pass
    integer(int64), value :: n
    real(real32), value :: k
    real(real32), intent(inout) :: y(0:n - 1)
    real(real32), intent(in) :: x(0:n - 1)
    integer(int64) :: i
    do i = 0, n - 1
      y(i) = k * x(i) + y(i)
    end do
  end subroutine saxpy32_pass

  real(real32) function saxpy32(y, x, k, n, reps) result(c)
    integer(int64), value :: n, reps
    real(real32), value :: k
    real(real32), intent(inout) :: y(0:n - 1)
    real(real32), intent(in) :: x(0:n - 1)
    integer(int64) :: r
    do r = 1, reps
      call saxpy32_pass(y, x, k, n)
    end do
    c = y(7) + y(n / 2) + y(n - 1)
  end function saxpy32
end module kern

program main
  use sizes
  use kern
  implicit none
  character(len=32) :: k, arg, mode
  character(len=64) :: res, prev
  integer :: reps, r
  integer(int64) :: t0, t1, rate, tot, j
  integer(int64), allocatable :: ts(:)
  real(real64), allocatable :: a64(:), b64(:)
  real(real32), allocatable :: a32(:), b32(:)

  call get_command_argument(1, k)
  call get_command_argument(2, arg)
  read (arg, *) reps
  call get_command_argument(3, mode)
  allocate (ts(reps), a64(0:v_vec - 1), b64(0:v_vec - 1), a32(0:v_vec - 1), b32(0:v_vec - 1))
  call system_clock(count_rate=rate)
  prev = ''
  do r = 1, reps
    do j = 0, v_vec - 1
      a64(j) = mod(j, 3_int64); b64(j) = mod(j, 2_int64)
      a32(j) = mod(j, 3_int64); b32(j) = mod(j, 2_int64)
    end do
    call system_clock(t0)
    if (trim(mode) == 'setup-only') then
      res = 'skip'
    else
    select case (trim(k))
    case ('fib');     write (res, '(i0)') fib(v_fib)
    case ('ack');     write (res, '(i0)') ack(v_ackm, v_ackn)
    case ('tailsum'); write (res, '(i0)') tsum(v_tsum, 0_int64)
    case ('sieve')
      tot = 0
      do j = 1, v_sieve_reps
        tot = tot + sieve(v_sieve)
      end do
      write (res, '(i0)') tot
    case ('prefix');  write (res, '(i0)') prefix_run(v_prefix, v_prefix_reps)
    case ('mandel');  write (res, '(i0)') mandel_run(v_mandel)
    case ('dot64');   write (res, '(f0.1)') dot64(a64, b64, v_vec, v_vec_reps)
    case ('dot32');   write (res, '(f0.1)') real(dot32(a32, b32, v_vec, v_vec_reps), real64)
    case ('saxpy64'); write (res, '(f0.1)') saxpy64(b64, a64, 2.0_real64, v_vec, v_vec_reps)
    case ('saxpy32'); write (res, '(f0.1)') real(saxpy32(b32, a32, 2.0_real32, v_vec, v_vec_reps), real64)
    case default
      write (0, *) 'unknown kernel ', trim(k)
      stop 2
    end select
    end if
    call system_clock(t1)
    ts(r) = (t1 - t0) * (1000000000_int64 / rate)
    if (r > 1 .and. res /= prev) then
      write (0, *) 'result changed'
      stop 1
    end if
    prev = res
  end do
  call sort(ts)
  write (*, '(a,1x,a,1x,i0,1x,i0)') trim(k), trim(res), ts(reps / 2 + 1), ts(1)
contains
  subroutine sort(x)
    integer(int64), intent(inout) :: x(:)
    integer :: i, jj
    integer(int64) :: t
    do i = 2, size(x)
      t = x(i); jj = i - 1
      do while (jj >= 1)
        if (x(jj) <= t) exit
        x(jj + 1) = x(jj); jj = jj - 1
      end do
      x(jj + 1) = t
    end do
  end subroutine sort
end program main
