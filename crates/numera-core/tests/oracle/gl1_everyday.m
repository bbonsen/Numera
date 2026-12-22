% GL-1: everyday builtins
% check: a b c d e f r cc g h i j k l m n o p q s t u v w y z
% matlab: z   (Octave writes `@(x) x .^ 2 + 1`, MATLAB `@(x)x.^2+1`)
a = fliplr([1 2 3]);
b = flipud([1; 2]);
c = rot90([1 2; 3 4]);
d = rot90([1 2; 3 4], -1);
e = flip(reshape(1:8, 2, 2, 2), 3);
f = sub2ind([3 4], [2 3], [3 4]);
[r, cc] = ind2sub([3 4], [8 12]);
g = logical([2 0 -1]);
h = strfind('abcabc', 'bc');
i = strcmpi('ABC', 'abc');
j = strncmp({'ab1', 'cd'}, 'ab', 2);
[k, l] = strtok('  hello world');
m = sscanf('3 4 5', '%d');
n = sscanf('x=1.5,y=2', 'x=%f,y=%f');
o = int2str(2.7);
p = dec2bin([1 5], 4);
q = hex2dec('FF');
s = gcd(12, 18) + lcm(4, 6);
t = primes(20);
u = isprime([1 2 9 11]);
v = nthroot(-27, 3);
w = [sind(180) cosd(90) sind(30) tand(45)];
y = log1p(1e-10);
z = func2str(@(x) x.^2 + 1);
