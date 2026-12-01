interface Props {
  name: string;
  count: number;
}

const React = {
  createElement(tag: any, props: Record<string, any> | null, ...children: any[]) {
    if (typeof tag === 'function') {
      return tag({ ...(props || {}), children });
    }
    return { tag, props: props || {}, children };
  },
};

function Greeting({ name, count }: Props) {
  return (
    <div id="greeting" className="box">
      <span>Hello, {name}!</span>
      <strong>Count: {count}</strong>
    </div>
  );
}

const tree = <Greeting name="KodKodJS" count={42} />;
console.log('JSX tree:', JSON.stringify(tree));
