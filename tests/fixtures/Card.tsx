import { memo, forwardRef } from 'react';
import { create } from 'zustand';

export type CardProps = { title: string };

export const Card = memo(function Card({ title }: CardProps) {
  return <Text>{title}</Text>;
});

export const Input = forwardRef<View, CardProps>((props, ref) => <View ref={ref} />);

export const Named = memo(CardImpl);

export const useStore = create<{ n: number }>()((set) => ({ n: 0 }));
